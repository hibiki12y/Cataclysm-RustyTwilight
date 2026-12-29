//! What a voltmeter or a plumber's toolkit shows about the networks of the
//! survivor's overmap tile (BN `voltmeter.lua` and the
//! `*_fluid_grid_connections` functions of `iuse.cpp`).

use anyhow::{ensure, Context, Result};

use super::World;
use crate::crafting::Requirements;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GridKind {
    Power,
    Fluid,
}

/// The way to a neighbouring overmap tile, in the order of BN
/// `six_cardinal_directions`: north, east, south, west, above and below.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GridJoin {
    pub connected: bool,
    /// The tiles of the network here and of the one there.
    pub sizes: [u16; 2],
    /// How often a new connection takes the materials. Zero in one network.
    pub units: u16,
}

pub const GRID_WAYS: usize = 6;

impl World<'_> {
    pub fn grid_join(&self, kind: GridKind, way: usize) -> Option<GridJoin> {
        match kind {
            GridKind::Power => self.wire_plan(way).map(|plan| GridJoin {
                connected: plan.connected,
                sizes: plan.sizes,
                units: plan.units,
            }),
            GridKind::Fluid => self.pipe_plan(way),
        }
    }

    /// What one tile of a new connection costs.
    pub fn grid_join_needs(&self, kind: GridKind) -> Result<&Requirements> {
        let id = match kind {
            GridKind::Power => "add_grid_connection",
            GridKind::Fluid => "add_fluid_grid_connection",
        };
        let recipes = self.map.catalog().recipe_catalog()?;
        recipes.requirements(id).context("no such requirement")
    }

    pub fn can_pay_join(&self, kind: GridKind, join: GridJoin) -> bool {
        let paid = || {
            let recipes = self.map.catalog().recipe_catalog()?;
            self.check_requirements(recipes, self.grid_join_needs(kind)?, join.units)
        };
        join.connected || join.units == 0 || paid().is_ok()
    }

    /// Connect or disconnect the neighbouring tile.
    pub fn change_join(&mut self, kind: GridKind, way: usize) -> Result<()> {
        ensure!(self.hp > 0, "the survivor is dead");
        match kind {
            GridKind::Power => {
                let recipes = self.map.catalog().recipe_catalog()?;
                self.toggle_wire(way, recipes)
            }
            GridKind::Fluid => self.toggle_pipe(way),
        }
    }
}
