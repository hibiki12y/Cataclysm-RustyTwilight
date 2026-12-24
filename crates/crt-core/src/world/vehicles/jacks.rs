//! BN `NEEDS_JACKING`: a wheel goes on or off only while something holds the
//! vehicle up (`veh_interact::update_part_requirements`). A jack in reach, a
//! crane or `SELF_JACK` part of the vehicle, or strength will do.
use super::{Vehicle, VehicleWork, World};
use crate::world::gates;
use anyhow::{ensure, Result};

/// BN `TOOL_LIFT_FACTOR`: one `JACK` level for each 500 kg.
const LEVEL_MG: u64 = 500_000_000;
/// BN `JACK_LIMIT`: a heavier vehicle asks no more of a jack.
const LIMIT_MG: u64 = 8_500_000_000;
/// BN `vehicle::lift_strength`: one point of strength for each 10 kg.
const STRENGTH_MG: u64 = 10_000_000;
/// BN `PICKUP_RANGE`.
const RANGE: u16 = 6;

/// What one piece of work on a `NEEDS_JACKING` part asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Jacking {
    /// Level of the `JACK` quality, or of `SELF_JACK` on the vehicle.
    pub level: i16,
    /// Strength that lifts the vehicle instead, and what the workers have.
    pub strength: u64,
    pub available_strength: u64,
    pub jack: bool,
}

impl Jacking {
    pub fn met(&self) -> bool {
        self.jack || self.available_strength >= self.strength
    }
}

impl World<'_> {
    /// The requirement of `work`, for the preview. None if it needs no jack.
    pub fn vehicle_jacking(&self, id: u32, work: &VehicleWork) -> Option<Jacking> {
        let v = self.vehicle(id)?;
        let part = match work {
            VehicleWork::Install { part, .. } => part,
            VehicleWork::Remove(index) => &v.parts.get(*index)?.part,
            VehicleWork::Repair(_) => return None,
        };
        self.jacking(v, part)
    }

    pub(super) fn ensure_jacked(&self, v: &Vehicle, part: &str) -> Result<()> {
        if let Some(need) = self.jacking(v, part) {
            ensure!(
                need.met(),
                "requires a jack of level {} or strength {}",
                need.level,
                need.strength
            );
        }
        Ok(())
    }

    fn jacking(&self, v: &Vehicle, part: &str) -> Option<Jacking> {
        if !self.in_wave(gates::VEH_WORKSHOP) {
            return None;
        }
        let data = &self.fleet.as_ref()?.data;
        if !data.parts().get(part)?.flags.contains("NEEDS_JACKING") {
            return None;
        }
        let mass = self.vehicle_mass_mg(v, data);
        let level = mass.min(LIMIT_MG).div_ceil(LEVEL_MG) as i16;
        Some(Jacking {
            level,
            strength: (mass / STRENGTH_MG).max(1),
            available_strength: self.lifting_strength(),
            jack: self.has_jack(v, level),
        })
    }

    /// BN `get_lift_strength_with_helpers`.
    fn lifting_strength(&self) -> u64 {
        let mut own = u64::from(self.survivor.map_or(8, |s| s.strength));
        let has =
            |id: &str| self.has_mutation(id) || self.training().is_some_and(|t| t.has_trait(id));
        if has("STRONGBACK") {
            own = own * 135 / 100;
        } else if has("BADBACK") {
            own = own * 100 / 135;
        }
        let helpers = self.work_helpers(u32::MAX);
        own + self
            .npcs()
            .filter(|n| helpers.contains(&n.id))
            .map(|n| u64::from(n.strength))
            .sum::<u64>()
    }

    fn has_jack(&self, v: &Vehicle, level: i16) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        let data = &fleet.data;
        let recipes = self.map.catalog().recipe_catalog().ok();
        let has = |item: &str, quality: &str| {
            recipes
                .as_ref()
                .and_then(|r| r.quality(item, quality))
                .is_some_and(|own| own >= level)
        };
        let near = |at: crate::Point| {
            at.x.abs_diff(self.player.x) <= RANGE && at.y.abs_diff(self.player.y) <= RANGE
        };
        let item = self
            .instances()
            .any(|it| it.position.map_or(true, near) && has(self.item_id(it.kind), "JACK"))
            || v.cargo.iter().any(|&id| {
                self.items
                    .cargo
                    .get(&id)
                    .is_some_and(|b| has(self.item_id(b.kind), "JACK"))
            });
        item || v.parts.iter().filter(|p| p.hp > 0).any(|p| {
            let Some(def) = data.parts().get(&p.part) else {
                return false;
            };
            // A crane is a tool to whoever stands near it.
            let crane = v.position(p.offset).is_some_and(near)
                && def
                    .extra
                    .get::<Vec<(String, i16)>>("qualities")
                    .ok()
                    .flatten()
                    .is_some_and(|q| q.iter().any(|(id, n)| id == "JACK" && *n >= level));
            crane || def.flags.contains("SELF_JACK") && has(&def.item, "SELF_JACK")
        })
    }
}
