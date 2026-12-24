//! Washing with the water and the power of the grids: joins the fluid network
//! (`W15`) to the wash job of `world::hygiene` (BN
//! `data/json/lua/plumbing.lua`, grid source).
//!
//! A shower or bathtub whose fluid network has a tank takes its water from
//! that network and the energy of warm water from the electric grid. A fixture
//! without a tank on its network keeps the earlier rule of the wash job (water
//! and batteries in reach). The effects of a wash stay those of the wash job,
//! and no new state is saved.

use anyhow::{ensure, Result};

use super::fluid::FluidOmt;
use crate::{
    gates,
    world::{work::Words, World},
    Point,
};

#[cfg(test)]
mod tests;

/// The whole charges of clean and of regular water on one network.
struct Stored {
    clean: u32,
    regular: u32,
}

/// Litres of water charges; a charge is a quarter litre.
fn litres(charges: u32) -> String {
    let tenths = (u64::from(charges) * 5 + 1) / 2;
    match tenths % 10 {
        0 => format!("{}", tenths / 10),
        rest => format!("{}.{rest}", tenths / 10),
    }
}

impl World<'_> {
    /// The fluid network that feeds the fixture at `p`, if the grid rule
    /// applies to it.
    pub(in crate::world) fn wash_network(&self, p: Point) -> Option<FluidOmt> {
        if !self.in_wave(gates::LUA_CORE_PLUMBING)
            || !self.in_wave(gates::W_FLUID_NETWORK)
            || self.settlement.is_none()
        {
            return None;
        }
        let omt = self.fluid_omt_of(p);
        (self.fluid_storage_stats_at(omt).tank_count > 0).then_some(omt)
    }

    fn network_water(&self, omt: FluidOmt) -> Stored {
        let stats = self.fluid_storage_stats_at(omt);
        let charges = |id: &str| {
            let ml = stats.stored_by_type.get(id).copied().unwrap_or(0);
            self.map
                .catalog()
                .item_definition(id)
                .and_then(|def| {
                    let volume = u128::try_from(def.volume_ml).ok().filter(|&n| n > 0)?;
                    u32::try_from(u128::from(ml) * u128::from(def.stack_size) / volume).ok()
                })
                .unwrap_or(0)
        };
        Stored {
            clean: charges("water_clean"),
            regular: charges("water"),
        }
    }

    /// BN takes clean water if the network has any, else regular water, and
    /// the one that it takes must be enough alone.
    pub(in crate::world) fn network_wash_liquid(
        &self,
        omt: FluidOmt,
        needed: u32,
    ) -> Option<&'static str> {
        let stored = self.network_water(omt);
        let (id, charges) = if stored.clean > 0 {
            ("water_clean", stored.clean)
        } else {
            ("water", stored.regular)
        };
        (charges >= needed).then_some(id)
    }

    /// Why a wash at `p` that needs `needed` charges has no water.
    pub(in crate::world) fn wash_water_shortage(&self, p: Point, needed: u32) -> Words {
        let Some(omt) = self.wash_network(p) else {
            return Words::new("물이 부족합니다.", "Not enough water to wash.");
        };
        let stored = self.network_water(omt);
        let (need, clean, regular) = (
            litres(needed),
            litres(stored.clean),
            litres(stored.regular),
        );
        Words::new(
            &format!("물 {need}L 필요. 깨끗한 물 {clean}L, 물 {regular}L."),
            &format!("Need {need} L: {clean} L clean, {regular} L regular."),
        )
    }

    pub(in crate::world) fn drain_wash_network(
        &mut self,
        omt: FluidOmt,
        liquid: &str,
        charges: u32,
    ) {
        // The plan of the job has checked the store.
        let _ = self.fluid_drain_liquid_charges(omt, liquid, charges);
    }

    /// The energy that a warm wash at the grid fixture `p` can take.
    pub(in crate::world) fn wash_grid_kj(&self, p: Point) -> u32 {
        let kj = self.grid_at(p).map_or(0, |grid| grid.available_kj());
        u32::try_from(kj).unwrap_or(u32::MAX)
    }

    pub(in crate::world) fn draw_wash_grid(&mut self, p: Point, kj: u32) -> Result<()> {
        ensure!(
            self.wash_grid_kj(p) >= kj,
            "not enough power for warm water"
        );
        self.draw_at(p, kj);
        Ok(())
    }
}
