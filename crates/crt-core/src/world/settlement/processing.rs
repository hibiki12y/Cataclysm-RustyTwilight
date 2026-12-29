//! Processing furniture state (`items-furnaces-kilns`, `I06:furnaces.kilns`):
//! active charcoal kilns, metal kilns, and arc furnaces, stored as a
//! [`Subsystem`] on `World::features` (omitted from saves when empty).

pub(super) mod furnaces;
pub(in crate::world) mod mill;
pub(in crate::world) mod multicooker;
pub(in crate::world) mod smoker;
pub(in crate::world) mod vats;

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::super::{features::subsystem::Subsystem, gates, World};
use crate::Point;

/// Kind of processing furnace running on a tile.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ProcessingKind {
    Kiln,
    MetalKiln,
    ArcFurnace,
}

impl ProcessingKind {
    /// BN burn duration in seconds (`kiln_full`: 6h, `arcfurnace_full`: 2h).
    pub const fn duration_seconds(self) -> u64 {
        match self {
            Self::Kiln | Self::MetalKiln => furnaces::KILN_SECONDS,
            Self::ArcFurnace => furnaces::ARCFURNACE_SECONDS,
        }
    }

    /// BN output item id when collected.
    pub const fn product_id(self) -> &'static str {
        match self {
            Self::Kiln | Self::MetalKiln => "charcoal",
            Self::ArcFurnace => "chem_carbide",
        }
    }

    /// BN unfinished item id held while burning.
    pub const fn unfinished_id(self) -> &'static str {
        match self {
            Self::Kiln | Self::MetalKiln => "unfinished_charcoal",
            Self::ArcFurnace => "unfinished_cac2",
        }
    }
}

/// One active furnace batch persisted across saves and zone visits.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcessingBatch {
    pub zone: String,
    pub at: Point,
    pub kind: ProcessingKind,
    /// Elapsed moves when the furnace was started.
    pub started_at: u64,
    /// Elapsed moves when the furnace finishes burning.
    pub finishes_at: u64,
    /// Unfinished product charges created on ignition.
    pub unfinished_charges: u32,
    /// Finished product charges yielded on collection.
    pub product_charges: u32,
}

/// Subsystem record holding all active processing batches, sorted strictly by
/// `(zone, at.y, at.x)` for deterministic serialization.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Processing {
    pub(super) batches: Vec<ProcessingBatch>,
}

impl Subsystem for Processing {
    fn wave() -> u16 {
        gates::ITEMS_FURNACES_KILNS
    }

    fn pass(_world: &mut World<'_>, _start: u64) {
        // BN kilns and arc furnaces finish lazily when examined after
        // `finishes_at`, so zone trips and waits preserve the exact deadline.
    }

    fn validate(&self, world: &World<'_>, _: &World<'_>) -> Result<()> {
        ensure!(!self.batches.is_empty(), "empty processing state");
        for batch in &self.batches {
            ensure!(!batch.zone.is_empty(), "empty processing zone");
            let expected_end = batch.started_at.saturating_add(
                batch
                    .kind
                    .duration_seconds()
                    .saturating_mul(crate::MOVES_PER_TURN as u64),
            );
            ensure!(
                batch.finishes_at == expected_end
                    && batch.started_at <= world.elapsed_moves
                    && (batch.zone != world.active_zone() || world.map.at(batch.at).is_some())
                    && batch.product_charges > 0
                    && batch.unfinished_charges > 0,
                "invalid processing batch"
            );
        }
        ensure!(
            self.batches
                .windows(2)
                .all(|w| (&w[0].zone, w[0].at.y, w[0].at.x) < (&w[1].zone, w[1].at.y, w[1].at.x)),
            "unsorted or duplicate processing batches"
        );
        Ok(())
    }
}
