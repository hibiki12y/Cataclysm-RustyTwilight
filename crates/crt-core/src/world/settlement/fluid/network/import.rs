//! BN fluid records on their way into the campaign (`B11:fluid`). The
//! importer keeps what it read; the grids are built on the finished map,
//! where the tank capacity is known.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::{edge, is_supported_liquid, orthogonal, stored_total, FluidNetworks, FluidOmt};
use super::{WATER, WATER_CLEAN};
use crate::world::{gates, World};

/// Links and stored millilitres of the BN grids of the imported area.
#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct NativeFluids {
    pub(in crate::world) links: BTreeSet<(FluidOmt, FluidOmt)>,
    #[serde(with = "super::pairs")]
    pub(in crate::world) stores: BTreeMap<FluidOmt, BTreeMap<String, u64>>,
}

impl NativeFluids {
    pub(in crate::world) fn is_empty(&self) -> bool {
        self.links.is_empty() && self.stores.is_empty()
    }

    pub(in crate::world) fn validate(&self) -> Result<()> {
        ensure!(!self.is_empty(), "empty BN fluid grids");
        ensure!(
            self.links
                .iter()
                .all(|&(a, b)| (a, b) == edge(a, b) && orthogonal(a, b)),
            "invalid BN fluid link"
        );
        ensure!(
            self.stores
                .values()
                .all(|s| !s.is_empty() && s.values().all(|&ml| ml > 0)),
            "invalid BN fluid store"
        );
        Ok(())
    }
}

/// BN `reduce_storage`: water goes first, then clean water, then the other
/// liquids in the order of their ids.
fn reduce(store: &mut BTreeMap<String, u64>, mut excess: u64) {
    let mut order = vec![WATER.to_owned(), WATER_CLEAN.to_owned()];
    order.extend(
        store
            .keys()
            .filter(|id| *id != WATER && *id != WATER_CLEAN)
            .cloned(),
    );
    for id in order {
        if let Some(ml) = store.get_mut(&id) {
            let taken = excess.min(*ml);
            *ml -= taken;
            excess -= taken;
            if *ml == 0 {
                store.remove(&id);
            }
        }
    }
}

impl World<'_> {
    /// Join the imported records to their grids. As BN does when it builds a
    /// grid, add the records of its tiles and cut what the tanks cannot hold.
    pub(in crate::world) fn install_native_fluids(&mut self, saved: &NativeFluids) -> Result<()> {
        if self.settlement.is_none() || !self.in_wave(gates::B_FLUID_STORAGE) {
            return Ok(());
        }
        self.require_fluid_network()?;
        ensure!(
            self.fluid_networks().is_none() && self.elapsed_moves == 0,
            "fluid networks already initialized"
        );
        self.fluid_networks_mut().links.clone_from(&saved.links);
        let mut joined = BTreeMap::<FluidOmt, BTreeMap<String, u64>>::new();
        for (&tile, store) in &saved.stores {
            let anchor = FluidNetworks::anchor(&self.fluid_grid_at(tile));
            let total = joined.entry(anchor).or_default();
            for (id, &ml) in store {
                ensure!(is_supported_liquid(self, id), "invalid stored fluid {id}");
                let sum = total.entry(id.clone()).or_insert(0);
                *sum = sum.saturating_add(ml);
            }
        }
        for (anchor, mut store) in joined {
            let (capacity, _) = self.grid_tank_metrics(&self.fluid_grid_at(anchor));
            let excess = stored_total(&store).saturating_sub(capacity);
            reduce(&mut store, excess);
            if !store.is_empty() {
                self.fluid_networks_mut().stores.insert(anchor, store);
            }
        }
        self.prune_fluid_networks();
        Ok(())
    }
}
