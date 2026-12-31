//! Fuel transfers use full charges only. The source item and its remaining
//! contents retain their physical identities, including after a reload.
use super::{World, MOVES_PER_TURN};
use crate::gates;
use anyhow::{ensure, Context, Result};

impl World<'_> {
    pub(in crate::world) fn implant_stat(&self, stat: &str) -> i32 {
        if !self.surgery_enabled() {
            return 0;
        }
        self.installed_bionics()
            .flat_map(|(b, _)| &b.stat_bonus)
            .filter(|(s, _)| s == stat)
            .map(|(_, n)| i32::from(*n))
            .sum()
    }
    pub(in crate::world) fn implant_strength(&self, base: u8) -> u8 {
        let limit = self.stat_limit(40);
        let base = self.mutation_modifiers().strength.apply(base, limit);
        #[cfg(feature = "lua")]
        let base = self.rpg_attribute(base, 0).min(limit);
        let radiation = if self.surgery_enabled() || self.in_wave(gates::SM_RADIATION_STRENGTH) {
            self.radiation_stat_mods().strength
        } else {
            0
        };
        let bonus = self.native_bonus(|e| e.strength)
            + radiation
            + self.relic_stat("STRENGTH", base)
            + self.addiction_stat_penalties()[0]
            + i32::from(self.stat_growth_bonus(crate::character::GrowableStat::Strength))
            + self.skill_boost_bonus(crate::character::GrowableStat::Strength)
            - self.fungal_strength_penalty();
        if !self.surgery_enabled() {
            return if bonus == 0 {
                base
            } else {
                (i32::from(base) + bonus).clamp(1, limit.into()) as u8
            };
        }
        let mut extra = self.implant_stat("STR") + bonus;
        for (b, _) in self
            .installed_bionics()
            .filter(|(b, _)| b.active_strength != 0 && self.bionic_active(&b.id))
        {
            extra += i32::from(b.active_strength);
        }
        if self.has_bionic("bio_power_weakness")
            && self.bionic_capacity_j() > 0
            && self.bionic_power_j() * 4 >= self.bionic_capacity_j() * 3
        {
            extra -= 3;
        }
        (i32::from(base) + extra).clamp(1, limit.into()) as u8
    }
    pub(in crate::world) fn implant_dispersion(&self) -> f64 {
        if !self.surgery_enabled() {
            return 1.;
        }
        self.installed_bionics()
            .map(|(b, _)| (1. + f64::from(b.dispersion)).max(0.))
            .product()
    }

    /// In a surgical campaign only a compatible installed fuel cell can
    /// convert the actual liquid's kJ per charge at its specified efficiency.
    pub fn liquid_fuel_j(&self, container: u64) -> Option<u32> {
        if !self.surgery_enabled() || self.instance(container)?.position.is_some() {
            return None;
        }
        let liquid = self.contents(container)?;
        let def = self.item_definition(liquid.kind)?;
        self.installed_bionics()
            .filter(|(b, _)| b.fuel_options.contains(&def.id))
            .map(|(b, _)| (b.fuel_efficiency * f64::from(def.fuel_j)).round() as u32)
            .filter(|n| *n > 0)
            .max()
    }
    pub(super) fn fuel_liquid(&mut self, container: u64, requested: u32) -> Result<u32> {
        let unit = self
            .liquid_fuel_j(container)
            .context("no compatible fuel cell")?;
        let stack = self.contents(container).expect("liquid");
        let room = (self.bionic_capacity_j() - self.bionic_power_j()) / u64::from(unit);
        let used = u64::from(requested.min(u32::from(stack.charges))).min(room) as u16;
        ensure!(self.hp > 0 && used > 0, "not enough fuel or capacity");
        self.remove_liquid_portions(container, used);
        self.bionics.as_mut().expect("enabled").power += u64::from(used) * u64::from(unit);
        self.reset_aim();
        self.advance_time(self.elapsed_cost(MOVES_PER_TURN))?;
        Ok(u32::from(used))
    }
    /// A cable draws from the same nearby grid charger as physical cells,
    /// never from the scenario's unlimited tutorial battery charger.
    pub fn implant_grid_limit(&self) -> u32 {
        if !self.surgery_enabled() {
            return 0;
        }
        let draw = self
            .installed_bionics()
            .map(|(b, _)| b.remote_j / 1000)
            .max()
            .unwrap_or(0);
        let room = (self.bionic_capacity_j() - self.bionic_power_j()) / 1000;
        draw.min(self.grid_charge_available())
            .min(room.min(u64::from(u32::MAX)) as u32)
    }
    pub fn charge_implant_grid(&mut self, amount: u32) -> Result<u32> {
        let n = amount.min(self.implant_grid_limit());
        ensure!(
            self.hp > 0 && n > 0,
            "need a powered grid charger and a cable implant"
        );
        self.draw_grid_charge(n);
        self.bionics.as_mut().expect("enabled").power += u64::from(n) * 1000;
        self.reset_aim();
        self.advance_time(self.elapsed_cost(MOVES_PER_TURN))?;
        Ok(n)
    }
}
