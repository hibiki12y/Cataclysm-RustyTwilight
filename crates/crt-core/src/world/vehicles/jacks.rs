//! BN `NEEDS_JACKING`: a wheel goes on or off only while something holds the
//! vehicle up (`veh_interact::update_part_requirements`). A jack in reach, a
//! crane or `SELF_JACK` part of the vehicle, or strength will do. Every other
//! part weighs on the same terms with the `LIFT` quality, unless it has
//! `NO_LIFT_REQ` or the world has `DISABLE_LIFTING`.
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
    /// A `LIFT` requirement for the weight of the part, not a `JACK` one.
    pub lift: bool,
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
            VehicleWork::Install { part, .. } | VehicleWork::Raise { part, .. } => part,
            VehicleWork::Remove(index) => &v.parts.get(*index)?.part,
            VehicleWork::Repair(_) => return None,
        };
        self.jacking(v, part)
    }

    pub(super) fn ensure_jacked(&self, v: &Vehicle, part: &str) -> Result<()> {
        if let Some(need) = self.jacking(v, part) {
            ensure!(
                need.met(),
                "requires a {} of level {} or strength {}",
                if need.lift { "lift" } else { "jack" },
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
        let def = data.parts().get(part)?;
        let jacked = def.flags.contains("NEEDS_JACKING");
        let mass = if jacked {
            self.vehicle_mass_mg(v, data)
        } else {
            let items = self.map.catalog();
            let lifting = !def.flags.contains("NO_LIFT_REQ")
                && !items.options().bool("DISABLE_LIFTING").unwrap_or(false);
            let weight = items
                .item_kind(&def.item)
                .and_then(|kind| self.item_definition(kind))
                .map_or(0, |d| d.weight_mg.max(0) as u64);
            // Anybody lifts what asks for one point of strength.
            if !lifting || weight < 2 * STRENGTH_MG {
                return None;
            }
            weight
        };
        let level = mass.min(LIMIT_MG).div_ceil(LEVEL_MG) as i16;
        let quality = if jacked { "JACK" } else { "LIFT" };
        Some(Jacking {
            level,
            strength: (mass / STRENGTH_MG).max(1),
            available_strength: self.lifting_strength(),
            jack: self.has_jack(v, level, quality),
            lift: !jacked,
        })
    }

    /// BN `get_lift_strength_with_helpers`.
    pub(super) fn lifting_strength(&self) -> u64 {
        // BN: the frame of a mech lifts with its own strength.
        let mut own = match self.ridden_mech_strength() {
            Some(mech) => u64::from(mech),
            None => u64::from(self.survivor.map_or(8, |s| s.strength)),
        };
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

    /// The strength of the mech that the survivor pilots, if it has one.
    pub(in crate::world) fn ridden_mech_strength(&self) -> Option<u16> {
        self.piloting_mech().then_some(())?;
        let bonus = self.ridden_animal()?.definition?.mech_str_bonus;
        (bonus != 0).then_some(bonus)
    }

    fn has_jack(&self, v: &Vehicle, level: i16, quality: &str) -> bool {
        let Some(fleet) = &self.fleet else {
            return false;
        };
        let data = &fleet.data;
        // BN counts `mech_str_addition() + 10` as a jack for any mount, and as
        // a lift only for a rideable mech.
        let mount = self
            .ridden_animal()
            .filter(|_| quality == "JACK" || self.piloting_mech())
            .map(|m| m.definition.map_or(0, |d| d.mech_str_bonus));
        if mount.is_some_and(|bonus| i32::from(bonus) + 10 >= i32::from(level)) {
            return true;
        }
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
            .any(|it| it.position.map_or(true, near) && has(self.item_id(it.kind), quality))
            || v.cargo.iter().any(|&id| {
                self.items
                    .cargo
                    .get(&id)
                    .is_some_and(|b| has(self.item_id(b.kind), quality))
            });
        let self_jack = quality == "JACK"
            && v.parts.iter().filter(|p| p.hp > 0).any(|p| {
                data.parts().get(&p.part).is_some_and(|def| {
                    def.flags.contains("SELF_JACK") && has(&def.item, "SELF_JACK")
                })
            });
        // A crane on this vehicle or any nearby unfolded vehicle counts as a tool
        // (BN `vehicle_selector(pos, PICKUP_RANGE, ...)`).
        let crane = self.vehicles().any(|other| {
            other.zone == self.active_zone()
                && other.folded_item.is_none()
                && other.parts.iter().filter(|p| p.hp > 0).any(|p| {
                    other.position(p.offset).is_some_and(near)
                        && data.parts().get(&p.part).is_some_and(|def| {
                            def.extra
                                .get::<Vec<(String, i16)>>("qualities")
                                .ok()
                                .flatten()
                                .is_some_and(|q| {
                                    q.iter().any(|(id, n)| id == quality && *n >= level)
                                })
                        })
                })
        });
        item || self_jack || crane
    }
}
