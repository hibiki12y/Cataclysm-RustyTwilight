//! BN checks a tank's contents only after more than ten minutes. Time is
//! stored as absolute seconds so an imported partial interval survives a
//! save, a change of zone and a change of power source.
use super::{refrigeration::Blackouts, State, Vehicle, VehicleCatalog, VehiclePart, World};
use crate::{Catalog, FoodStorage, FoodTemperature};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

const CHECK_INTERVAL: u64 = 601;
const MAX_ROT: u64 = i32::MAX as u64;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TankLiquid {
    pub poison: u8,
    /// The taint flags, as of a liquid in a vessel.
    #[serde(default, skip_serializing_if = "crate::Marks::is_none")]
    pub marks: crate::Marks,
    pub rot_seconds: u64,
    pub last_rot_check: u64,
}

fn shelf_life(data: &Catalog, name: &str) -> Option<u64> {
    data.food_stats(data.item_kind(name)?)
        .map(|f| f.spoils_seconds)
}

impl TankLiquid {
    pub(in crate::world) fn fresh(data: &Catalog, name: &str, now: u64) -> Option<Self> {
        (shelf_life(data, name)? > 0).then_some(Self {
            poison: 0,
            marks: Default::default(),
            rot_seconds: 0,
            last_rot_check: now,
        })
    }

    /// `taint` allows the flags and any poison of `b-tainted-food`.
    pub(in crate::world) fn valid(&self, name: &str, now: u64, taint: bool) -> bool {
        let max_poison = crate::world::items::max_water_poison(name);
        (taint || self.poison <= max_poison && self.marks.is_none())
            && self.rot_seconds <= MAX_ROT
            && self.last_rot_check <= now
    }

    /// Sewage is a charge-counted AMMO item in BN. Like bottled sewage,
    /// it can retain poison even though it has no edible slot or food age.
    pub(in crate::world) fn valid_source(
        &self,
        data: &Catalog,
        name: &str,
        now: u64,
        taint: bool,
    ) -> bool {
        // Water does not spoil, and only its taint needs a record.
        let tainted = taint
            && matches!(name, "water" | "water_clean" | "water_sewage")
            && (self.poison > 0 || !self.marks.is_none());
        self.valid(name, now, taint)
            && (shelf_life(data, name).is_some()
                || (name == "water_sewage" && self.poison > 0 || tainted) && self.rot_seconds == 0)
    }

    /// Resolve one possibly overdue native check, then whole 601-second
    /// intervals at the same rate. Truncate each individual BN addition.
    fn advance(&mut self, start: u64, end: u64, rate: u32, shelf: u64) {
        if start >= end || end.saturating_sub(self.last_rot_check) < CHECK_INTERVAL {
            return;
        }
        let first = (self.last_rot_check + CHECK_INTERVAL).max(start + 1);
        let add = |dt: u64| dt.saturating_mul(u64::from(rate)) / 3600;
        let limit = shelf.saturating_mul(2);
        if self.rot_seconds <= limit {
            self.rot_seconds = self
                .rot_seconds
                .saturating_add(add(first - self.last_rot_check))
                .min(MAX_ROT);
        }
        let repeats = (end - first) / CHECK_INTERVAL;
        let delta = add(CHECK_INTERVAL);
        if self.rot_seconds <= limit && delta > 0 {
            let ticks = repeats.min((limit - self.rot_seconds) / delta + 1);
            self.rot_seconds = self
                .rot_seconds
                .saturating_add(ticks.saturating_mul(delta))
                .min(MAX_ROT);
        }
        self.last_rot_check = first + repeats * CHECK_INTERVAL;
    }
}

/// A native starting checkpoint must keep the complete set of tank
/// mounts, including empty tanks and their individual power switches.
fn starting_tanks<'a>(
    v: &'a Vehicle,
    data: &'a VehicleCatalog,
) -> impl Iterator<Item = (usize, &'a VehiclePart, bool)> + 'a {
    v.parts.iter().enumerate().filter_map(move |(i, p)| {
        data.parts()
            .get(&p.part)?
            .flags
            .contains("FLUIDTANK")
            .then_some((i, p, v.cooling_parts.contains(&i)))
    })
}

impl World<'_> {
    pub fn enable_tank_liquids(&mut self) -> Result<()> {
        let state = &mut self.fleet.as_mut().context("vehicles disabled")?.state;
        ensure!(
            self.hp > 0
                && self.elapsed_moves == 0
                && state.vehicles.is_empty()
                && !state.tank_liquids,
            "enable liquid tanks before placing vehicles"
        );
        state.tank_liquids = true;
        Ok(())
    }

    pub fn tank_liquids_enabled(&self) -> bool {
        self.fleet.as_ref().is_some_and(|f| f.state.tank_liquids)
    }

    pub fn tank_turn(&self) -> u64 {
        self.fleet
            .as_ref()
            .map_or(0, |f| f.calendar.seconds(self.elapsed_moves))
    }

    /// A stale menu can refer to a removed tank or to a different kind of
    /// part at the old index. Only read the current vehicle's live mount.
    pub fn tank_temperature(&self, id: u32, part: usize) -> Option<FoodTemperature> {
        let fleet = self.fleet.as_ref().filter(|f| f.state.tank_liquids)?;
        let v = self.vehicle(id).filter(|v| v.folded_item.is_none())?;
        let def = fleet.data.parts().get(&v.parts.get(part)?.part)?;
        def.flags
            .contains("FLUIDTANK")
            .then(|| self.tank_storage(v, part, v.cooling_parts.contains(&part)))
    }

    fn tank_storage(&self, v: &Vehicle, part: usize, cooled: bool) -> FoodTemperature {
        // The import preview has no climate. It never advances the clock.
        if self.environment.is_none() {
            return FoodStorage::Ambient.at(18., false);
        }
        self.compartment_temperature(v, part, cooled)
    }

    pub(in crate::world) fn advance_tank_liquids(&mut self, start: u64, outages: &Blackouts) {
        let Some(fleet) = self.fleet.as_ref().filter(|f| f.state.tank_liquids) else {
            return;
        };
        let (from, now) = (fleet.calendar.seconds(start), self.tank_turn());
        if from == now {
            return;
        }
        let mut updates = Vec::new();
        for v in self.vehicles() {
            for (i, part) in v.parts.iter().enumerate() {
                let Some(mut liquid) = part
                    .liquid
                    .filter(|liquid| now.saturating_sub(liquid.last_rot_check) >= CHECK_INTERVAL)
                else {
                    continue;
                };
                let Some(shelf) = part
                    .fuel
                    .as_deref()
                    .and_then(|name| shelf_life(self.map.catalog(), name))
                    .filter(|&s| s > 0)
                else {
                    continue;
                };
                let mut start = from;
                if let Some((at, _)) = outages
                    .get(&v.id)
                    .filter(|(_, enabled)| enabled.contains(&i))
                {
                    let cutoff = fleet.calendar.seconds(*at).clamp(from, now);
                    liquid.advance(
                        start,
                        cutoff,
                        self.tank_storage(v, i, true).rot_per_hour,
                        shelf,
                    );
                    start = cutoff;
                }
                liquid.advance(
                    start,
                    now,
                    self.tank_storage(v, i, v.cooling_parts.contains(&i))
                        .rot_per_hour,
                    shelf,
                );
                updates.push((v.id, i, liquid));
            }
        }
        for (id, index, liquid) in updates {
            self.vehicle_mut(id).parts[index].liquid = Some(liquid);
        }
    }

    pub(super) fn validate_tank_liquids(&self, saved: &State) -> Result<()> {
        ensure!(
            saved.tank_liquids == self.tank_liquids_enabled(),
            "vehicle liquid rules changed"
        );
        let now = self.tank_turn();
        for v in &saved.vehicles {
            if saved.tank_liquids && self.elapsed_moves == 0 && self.map.native.is_some() {
                if let Some(original) = self.vehicle(v.id) {
                    let data = &self.fleet.as_ref().expect("enabled").data;
                    ensure!(
                        starting_tanks(v, data).eq(starting_tanks(original, data)),
                        "changed original vehicle tank"
                    );
                }
            }
            for p in &v.parts {
                let shelf = p
                    .fuel
                    .as_deref()
                    .and_then(|name| shelf_life(self.map.catalog(), name));
                if let Some(liquid) = p.liquid {
                    let name = p.fuel.as_deref().context("unidentified tank contents")?;
                    ensure!(
                        saved.tank_liquids
                            && p.hp > 0
                            && p.charges > 0
                            && liquid.valid_source(
                                self.map.catalog(),
                                name,
                                now,
                                self.in_wave(crate::world::gates::B_TAINTED_FOOD)
                            ),
                        "invalid vehicle liquid state"
                    );
                    // An overdue native check runs on the first complete
                    // second. Folded vehicles and stable liquids do not tick.
                    if self.elapsed_moves >= u64::from(crate::MOVES_PER_TURN)
                        && v.folded_item.is_none()
                        && shelf.is_some_and(|s| s > 0)
                    {
                        ensure!(
                            now - liquid.last_rot_check < CHECK_INTERVAL,
                            "overdue vehicle tank check"
                        );
                    }
                } else {
                    ensure!(
                        !saved.tank_liquids || p.charges == 0 || !shelf.is_some_and(|s| s > 0),
                        "missing perishable tank clock"
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Run the measured BN temperature changes across partial checks.
    /// Even a frozen interval must move the last check forward.
    #[test]
    fn tank_rot_uses_full_seconds_and_truncates_each_check() {
        let mut milk = TankLiquid {
            poison: 0,
            marks: Default::default(),
            rot_seconds: 90,
            last_rot_check: 0,
        };
        for (start, stop, rate, expected, checked) in [
            (0, 599, 3600, 90, 0),
            (599, 600, 3600, 90, 0),
            (600, 601, 3600, 691, 601),
            (601, 1202, 3600, 1292, 1202),
            (1202, 1803, 0, 1292, 1803),
            (1803, 2404, 4471, 2038, 2404),
            (2404, 3005, 8941, 3530, 3005),
        ] {
            milk.advance(start, stop, rate, 36_000);
            assert_eq!((milk.rot_seconds, milk.last_rot_check), (expected, checked));
        }
        let mut split = milk;
        for second in 3005..4808 {
            split.advance(second, second + 1, 8941, 36_000);
        }
        milk.advance(3005, 4808, 8941, 36_000);
        assert_eq!(milk, split);
        assert_eq!(milk.rot_seconds, 3530 + 3 * 1492);
    }
}
