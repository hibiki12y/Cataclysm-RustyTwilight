//! Reuse the crafting planner for BN install, removal and repair materials.
//! A successful operation consumes the base item only on installation.
use super::{
    PartDefinition, TurretRef, Vehicle, VehicleCatalog, VehiclePart, VehicleReport, World,
    MAX_PARTS,
};
use crate::{
    catalog::duration,
    crafting::{Component, RecipeCatalog},
    MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VehicleWork {
    Install {
        part: String,
        offset: [i16; 2],
    },
    /// The first frame of a new deck on top of the vehicle.
    Raise {
        part: String,
        offset: [i16; 2],
    },
    Remove(usize),
    Repair(usize),
}

impl Vehicle {
    fn mounts(&self, data: &VehicleCatalog, offset: [i16; 2], flag: &str) -> bool {
        self.working(data)
            .any(|(p, d)| p.offset == offset && d.has_flag(flag))
    }
    /// Broken mounts still physically support attached parts in a save.
    pub(super) fn supports(
        &self,
        data: &VehicleCatalog,
        part: &VehiclePart,
        need_working: bool,
    ) -> bool {
        data.parts()[&part.part]
            .flags
            .iter()
            .filter_map(|f| f.strip_prefix("NEEDS_"))
            .filter(|f| f.contains("MOUNT"))
            .all(|mount| {
                self.parts.iter().any(|p| {
                    p.offset == part.offset
                        && (!need_working || p.hp > 0)
                        && data.parts()[&p.part].has_flag(mount)
                })
            })
    }
}

impl World<'_> {
    pub fn vehicle_work(
        &mut self,
        id: u32,
        work: VehicleWork,
        recipes: &RecipeCatalog,
        skills: &BTreeMap<String, u8>,
    ) -> Result<VehicleReport> {
        use VehicleWork::*;
        ensure!(!self.grabbed(), "break the grab first");
        ensure!(
            !self.conjured_vehicle(id),
            "a conjured vehicle cannot be worked on"
        );
        let raised = matches!(work, Raise { .. });
        let mut v = if raised {
            self.deck_to_raise(id)?
        } else {
            self.vehicle(id).context("unknown vehicle")?.clone()
        };
        let host = self.vehicle(id).context("unknown vehicle")?;
        ensure!(
            self.hp > 0
                && self.off_the_vehicle(host)
                && self.deck_in_reach(&v)
                && !self.vehicle_has_cables(id)
                && !self.under_way(host)
                && !v.shines(),
            "park and leave vehicle before working"
        );
        let data = &self.fleet.as_ref().expect("enabled").data;
        let (name, offset, key) = match &work {
            Install { part, offset } | Raise { part, offset } => {
                (part.as_str(), *offset, "install")
            }
            Repair(i) | Remove(i) => {
                let current = v.parts.get(*i).context("unknown part index")?;
                (
                    current.part.as_str(),
                    current.offset,
                    if matches!(work, Repair(_)) {
                        "repair"
                    } else {
                        "removal"
                    },
                )
            }
        };
        let def = data.parts().get(name).context("unknown vehicle part")?;
        let rule = def
            .requirements
            .get(key)
            .filter(|v| v.is_object())
            .context("unsupported vehicle work")?;
        for pair in rule["skills"].as_array().into_iter().flatten() {
            let skill = pair[0].as_str().context("invalid vehicle skill")?;
            let level = pair[1].as_u64().context("invalid vehicle skill level")?;
            ensure!(
                u64::from(*skills.get(skill).unwrap_or(&0)) >= level,
                "requires {skill} {level}"
            );
        }
        let moves = match rule.get("time") {
            None => MOVES_PER_TURN,
            Some(v) if v.is_u64() => u32::try_from(v.as_u64().expect("number"))?,
            Some(v) => u32::try_from(duration(v).context("invalid work time")?)?
                .checked_mul(MOVES_PER_TURN)
                .context("work time overflow")?,
        };
        if !matches!(work, Repair(_)) {
            self.ensure_jacked(host, name)?;
        }
        let at = v.position(offset).context("part outside map")?;
        ensure!(self.mount_in_reach(&v, at), "mount out of reach");
        let mut requirements = recipes.resolve(rule)?;
        let mut next = self.clone();
        let mut report = VehicleReport::default();
        let mut recover = false;
        let turrets = self.turrets_enabled();
        // The mounted gun is the item of a turret part, with all it holds.
        let mut mounted = None;
        let mut released = None;
        let mut removed_part = None;
        let mut drained = Vec::new();
        let mut ended = false;
        match work {
            Install { part, .. } | Raise { part, .. } => {
                ensure!(
                    v.parts.len() < MAX_PARTS
                        && (v.occupies(at)
                            || if v.is_upper_deck() {
                                self.lowest_deck(id).is_some_and(|base| {
                                    self.deck_square_is_free(base, &v.zone, offset)
                                })
                            } else {
                                self.has_room(&v, at)
                            }),
                    "invalid mount position"
                );
                self.check_deck_mount(&v, def, offset)?;
                super::fittings::permit!(
                    !raised || self.racked_vehicles(host.base()).is_empty(),
                    "거치대에 실은 차량을 먼저 내리세요.",
                    "Unload the bike rack first."
                );
                let frame = def.location == "structure";
                ensure!(
                    frame
                        || v.mounts(data, offset, "MOUNTABLE")
                        || (self.vehicle_assembly_enabled()
                            && v.working(data)
                                .any(|(p, d)| p.offset == offset && d.location == "structure")),
                    "frame required"
                );
                ensure!(
                    !v.parts.iter().any(|p| p.offset == offset
                        && (p.part == part
                            || !def.location.is_empty()
                                && data.parts()[&p.part].location == def.location)),
                    "mount occupied"
                );
                let part_id = super::PartCache(data.part_id(&part));
                let mut new = VehiclePart::new(part, offset, def.durability);
                new.part_id = part_id;
                ensure!(v.supports(data, &new, true), "missing support");
                if self.door_fittings_enabled() {
                    if let Some(reason) =
                        super::access::fitting_support_reason(&v, data, def, offset)
                    {
                        anyhow::bail!(reason);
                    }
                }
                if let Some(kind) = def.cooler_for(self.tank_liquids_enabled()) {
                    if v.cooling_parts
                        .iter()
                        .any(|&i| data.parts()[&v.parts[i].part].cooler() == Some(kind))
                    {
                        v.cooling_parts.insert(v.parts.len());
                    }
                }
                if turrets {
                    check_turret_mount(&v, data, def, offset)?;
                }
                super::noise::join(&v, &mut new, data);
                v.parts.push(new);
                ensure!(!frame || self.stays_joined(&v), "detached frame");
                if turrets && def.has_flag("TURRET") {
                    let kind = self.map.catalog().item_kind(&def.item);
                    let gun = self.instances().find(|it| {
                        Some(it.kind) == kind
                            && !it.equipped
                            && self.usable_here(it.id, it.position)
                    });
                    let gun = gun.with_context(|| format!("missing {}", def.item))?;
                    mounted = Some((v.parts.len() - 1, gun.id));
                } else {
                    requirements.components.push(vec![Component {
                        id: def.item.clone(),
                        count: 1,
                        recoverable: false,
                    }]);
                }
                if self
                    .map
                    .catalog()
                    .item_definition(&def.item)
                    .is_some_and(|it| it.battery.is_some())
                {
                    let plan = self.check_requirements(recipes, &requirements, 1)?;
                    let item = plan.components.last().context("missing battery")?.id;
                    v.battery_j +=
                        u64::from(self.battery(item).context("missing battery")?.charges) * 1000;
                }
            }
            Remove(i) => {
                if self.door_fittings_enabled() {
                    if let Some(reason) = super::access::fitting_remove_reason(&v, data, i) {
                        anyhow::bail!(reason);
                    }
                }
                self.systems().detach(&v, i)?;
                ensure!(
                    !self.rack_part_occupied(v.id, i),
                    "unload racked vehicle before removing bike rack"
                );
                v.release_mount(i)?;
                let mut old = v.parts.remove(i);
                removed_part = Some(i);
                super::labels::keep(&mut v, &old);
                // The frames of the lowest deck keep an upper one in place.
                ended = v.parts.is_empty() && v.is_upper_deck();
                ensure!(
                    (!v.parts.is_empty() || ended) && old.charges == 0,
                    "empty tank or retain a frame"
                );
                if def.location == "structure" {
                    ensure!(
                        v.is_upper_deck() || v.prototype != "none" || offset != [0, 0],
                        "retain the starting frame"
                    );
                    ensure!(
                        !v.occupies(at) && self.stays_joined(&v),
                        "removal would disconnect the frame"
                    );
                }
                ensure!(
                    v.parts
                        .iter()
                        .filter(|p| p.offset == offset)
                        .all(|p| v.supports(data, p, true)),
                    "remove dependents first"
                );
                ensure!(
                    v.battery_j <= v.capacity(data, self.map.catalog()),
                    "discharge battery before removal"
                );
                ensure!(
                    self.cargo_volume(&v).is_some_and(|n| n <= v.storage(data)),
                    "empty cargo before removal"
                );
                ensure!(
                    !(turrets
                        && def.has_flag("TURRET_MOUNT")
                        && v.parts.iter().any(
                            |p| p.offset == offset && data.parts()[&p.part].has_flag("TURRET")
                        )),
                    "remove dependents first"
                );
                if old.hp > 0 {
                    ensure!(self.can_drop_at(self.player), "no room for removed part");
                    match World::turret_gun_of(&old) {
                        Some(gun) => released = Some(gun),
                        None => recover = true,
                    }
                }
                drained = old.drain_contents();
            }
            Repair(i) => {
                ensure!(v.parts[i].hp < def.durability, "part undamaged");
                v.parts[i].hp = def.durability;
            }
        }
        if !raised {
            self.ensure_nobody_is_shut_in(host, &v)?;
        }
        let bared = (removed_part.is_some() && v.is_upper_deck()).then(|| v.zone.clone());
        next.consume_requirements(recipes, &requirements, 1)?;
        let id = if raised {
            next.add_deck(v.base(), v)?
        } else if ended {
            next.end_deck(id);
            id
        } else {
            *next.vehicle_mut(id) = v;
            id
        };
        if let Some(ref zone) = bared {
            next.let_fall(zone, &[at]);
        }
        if let Some(removed) = removed_part {
            next.shift_rack_parts(id, removed);
        }
        if let Some((part, gun)) = mounted {
            next.mount_gun(TurretRef { vehicle: id, part }, gun)?;
        }
        if let Some(gun) = released {
            let zone = self.active_zone().to_owned();
            next.drop_stored_items(&zone, self.player, std::iter::once(gun));
            report.produced.push(gun);
        }
        next.refresh_vehicle_sight();
        next.reset_aim();
        next.advance_time(moves.max(1))?;
        if recover && next.hp > 0 {
            next.make_product(&def.item, 1, self.player, None, &mut report.produced)?;
        }
        if next.hp > 0 {
            for content in drained {
                if next.map.catalog().item_definition(&content.id).is_some() {
                    next.make_product(
                        &content.id,
                        content.charges,
                        self.player,
                        None,
                        &mut report.produced,
                    )?;
                }
            }
            if let Some(zone) = bared.filter(|z| z == next.active_zone()) {
                next.let_fall(&zone, &[self.player]);
            }
        }
        report.elapsed = next.elapsed_moves - self.elapsed_moves;
        *self = next;
        Ok(report)
    }

    /// Work on a vehicle must leave whoever stands in it a way to be there.
    fn ensure_nobody_is_shut_in(&self, before: &Vehicle, after: &Vehicle) -> Result<()> {
        if !self.in_wave(super::super::gates::VEH_ACCESS_DOORS) {
            return Ok(());
        }
        let data = &self.fleet.as_ref().expect("enabled").data;
        // The same squares that the check of a save accepts.
        let free = |v: &Vehicle, at| {
            v.mount_at(at).map_or(true, |offset| {
                v.tread(data, offset).is_some() || v.left_behind_a_door(data, offset)
            })
        };
        let here = (before.zone == self.active_zone()).then_some(self.player);
        let shut = here
            .into_iter()
            .chain(
                self.npcs()
                    .filter(|n| n.alive() && n.zone == before.zone)
                    .map(|n| n.position),
            )
            .chain(self.monsters_in(&before.zone).iter().map(|z| z.position))
            .filter(|&at| before.occupies(at))
            // Whoever stands on an upper deck would fall.
            .any(|at| {
                free(before, at) && !free(after, at)
                    || before.is_upper_deck() && !after.occupies(at)
            });
        ensure!(!shut, "someone is standing there");
        Ok(())
    }
}

/// BN's mount rules for turrets (`veh_interact` and `vehicle::can_mount`).
fn check_turret_mount(
    v: &Vehicle,
    data: &VehicleCatalog,
    new: &PartDefinition,
    offset: [i16; 2],
) -> Result<()> {
    let here = |flag: &str| {
        v.parts
            .iter()
            .any(|p| p.offset == offset && data.parts()[&p.part].has_flag(flag))
    };
    if new.has_flag("TURRET") {
        ensure!(
            v.working(data)
                .any(|(p, d)| p.offset == offset && d.has_flag("TURRET_MOUNT")),
            "missing support"
        );
        ensure!(!here("TURRET"), "mount occupied");
    }
    ensure!(
        !(new.has_flag("TURRET_MOUNT") && here("TURRET_MOUNT")),
        "mount occupied"
    );
    ensure!(
        !((new.has_flag("TURRET_CONTROLS") || new.has_flag("LASER_DESIGNATOR")) && here("MANUAL")),
        "no controls on a manual turret"
    );
    Ok(())
}
