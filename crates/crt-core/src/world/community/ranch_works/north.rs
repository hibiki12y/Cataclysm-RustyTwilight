//! Campaigns before wave 1 stop at the northern fence of the clinic. BN
//! keeps five more rows of pasture and two eastern columns in the same
//! overmap special. A report may change any of its sections.
use super::{CommunityCatalog, MissionDefinition};
use crate::{Catalog, MapLibrary};
use anyhow::Result;

impl MissionDefinition {
    pub(crate) fn whole_ranch(&self) -> bool {
        self.site.whole_ranch
    }
}

impl CommunityCatalog {
    /// The same jobs as `with_ranch_works` on all 81 ground sections.
    pub fn with_whole_ranch(
        self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<Self> {
        self.prepare_ranch(selected, data, maps, seed, true)
    }
}
