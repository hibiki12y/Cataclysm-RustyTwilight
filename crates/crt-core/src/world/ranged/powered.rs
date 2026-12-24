//! Guns that draw power from a UPS for each shot (BN `ups_charges`,
//! `ranged::fire_gun` and `Character::use_charges`). The Unified Power System
//! bionic pays first, then the carried UPS in the order of their ids.

use super::{Item, World};
use crate::world::{gates, RangedWeaponState};
use crate::{GunStats, Outcome};

impl<'a> World<'a> {
    /// The UPS gun of this type. None in a campaign without the rule, where
    /// such a gun stays a thing that no hand can fire.
    pub(in crate::world) fn ups_gun(&self, kind: Item) -> Option<&'a GunStats> {
        if !self.in_wave(gates::ITEMS_GUN_AUXILIARY_UPS) {
            return None;
        }
        self.map.catalog().ups_gun(kind)
    }

    /// Whether this type draws on a UPS. True inside means that it takes no
    /// round at all.
    pub fn ups_gun_type(&self, kind: Item) -> Option<bool> {
        Some(self.ups_gun(kind)?.ammo_types.is_empty())
    }

    /// Whether the power cannot pay one shot of the wielded gun.
    pub fn gun_power_short(&self) -> bool {
        let drain = self.weapon_instance().map_or(0, |id| self.ups_drain(id));
        drain > self.gun_power()
    }

    /// The power that one shot of this carried gun takes. Zero for a gun
    /// without a UPS and for a selected auxiliary barrel.
    pub fn ups_drain(&self, weapon: u64) -> u32 {
        let Some((_, batch)) = self.items.batch(weapon) else {
            return 0;
        };
        if self.ups_gun(batch.kind).is_none() || self.selected_auxiliary(weapon).is_some() {
            return 0;
        }
        let parts = self.mod_kinds(weapon);
        self.map.catalog().ups_drain(batch.kind, &parts)
    }

    /// Each carried UPS with its own charges and the power of one of them.
    fn gun_supplies(&self) -> Vec<(u64, Item, u32, u32)> {
        let data = self.map.catalog();
        self.items
            .batches()
            .filter(|(_, batch)| batch.position.is_none())
            .filter(|&(_, batch)| {
                self.item_definition(batch.kind)
                    .is_some_and(|d| d.flags.contains("IS_UPS"))
            })
            .map(|(id, batch)| {
                let charges = self.ups_item_charges(id, batch.kind);
                (id, batch.kind, charges, data.ups_efficiency(batch.kind))
            })
            .collect()
    }

    /// BN `charges_of("UPS")`: all the power that a gun can draw on.
    pub fn gun_power(&self) -> u32 {
        if !self.in_wave(gates::ITEMS_GUN_AUXILIARY_UPS) {
            return 0;
        }
        let bionic = if self.bionic_active("bio_ups") {
            u32::try_from(self.bionic_power_j() / 1000).unwrap_or(u32::MAX)
        } else {
            0
        };
        self.gun_supplies()
            .into_iter()
            .fold(bionic, |total, (_, _, charges, each)| {
                total.saturating_add(charges.saturating_mul(each))
            })
    }

    /// Take the power of one shot. The caller has checked [`World::gun_power`].
    pub(in crate::world) fn draw_gun_power(&mut self, drain: u32) {
        let mut left = drain;
        if left > 0 && self.bionic_active("bio_ups") {
            let paid = self.drain_bionic_power_kj(u64::from(left));
            left = left.saturating_sub(u32::try_from(paid).unwrap_or(left));
        }
        for (id, kind, charges, each) in self.gun_supplies() {
            if left == 0 {
                break;
            }
            let used = left.min(charges.saturating_mul(each));
            if used == 0 {
                continue;
            }
            // BN item::use_ups_charges rounds a part of a charge by chance.
            let mut taken = used / each;
            let rest = used % each;
            if rest > 0 {
                let rolls = &mut self.ranged.as_mut().expect("ranged enabled").rolls;
                taken += u32::from(rolls.below(u64::from(each)) < u64::from(rest));
            }
            if taken == 0 || self.drain_ups_item(id, kind, taken.min(charges)) {
                left -= used;
            }
        }
    }

    /// Whether this gun takes no round at all, as a laser does.
    pub(in crate::world) fn fires_power(&self, weapon: u64, gun: &GunStats) -> bool {
        gun.ammo_types.is_empty()
            && self
                .items
                .batch(weapon)
                .is_some_and(|(_, batch)| self.ups_gun(batch.kind).is_some())
    }

    /// A gun without rounds counts the shots that the power pays for.
    pub(in crate::world) fn ups_ranged(
        &self,
        id: u64,
        gun: &GunStats,
    ) -> Option<RangedWeaponState> {
        if !self.fires_power(id, gun) {
            return None;
        }
        let weapon = self.items.batch(id)?.1.kind;
        let shots = self.gun_power() / self.ups_drain(id).max(1);
        let rounds = u16::try_from(shots).unwrap_or(u16::MAX);
        Some(RangedWeaponState {
            weapon,
            magazine: None,
            magazine_id: None,
            ammo: Some(weapon),
            rounds,
            capacity: rounds,
            range: gun.powered_shot().range,
        })
    }

    /// BN `ranged::fire_gun`: a burst ends where the power ends.
    pub(in crate::world) fn ups_shot_limit(&self, weapon: u64, shots: u16) -> Result<u16, Outcome> {
        let drain = self.ups_drain(weapon);
        if drain == 0 {
            return Ok(shots);
        }
        let paid = u16::try_from(self.gun_power() / drain).unwrap_or(u16::MAX);
        match shots.min(paid) {
            0 => Err(Outcome::NoAmmo),
            n => Ok(n),
        }
    }
}
