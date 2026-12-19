//! Only constant light from a resolved GENERIC is independent of tool
//! power or item processing. Covered atomic lamps have no LIGHT_ flag.
use super::World;
use crate::{Item, Point};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Sources {
    pub(super) carried: u16,
    pub(super) ground: Vec<(Point, u16)>,
}

#[derive(Clone, Debug)]
pub(super) struct Lights {
    pub(super) kinds: BTreeMap<Item, u16>,
    /// Used only to invalidate observations. Direct queries read live stacks.
    pub(super) observed: Sources,
}

impl Lights {
    pub(super) fn sources(&self, world: &World<'_>) -> Sources {
        let carried = self
            .kinds
            .iter()
            .filter_map(|(&kind, &power)| (world.count(kind) > 0).then_some(power))
            .max()
            .unwrap_or(0);
        Sources {
            carried,
            ground: world.items.ground_lights(&self.kinds),
        }
    }
}

impl World<'_> {
    /// Resolve item light once per campaign. Legacy games continue using
    /// only their original terrain, flashlight and character light rules.
    pub fn enable_passive_lights(&mut self) -> Result<()> {
        let senses = self
            .senses
            .as_mut()
            .context("passive lights require perception")?;
        ensure!(
            self.hp > 0 && self.elapsed_moves == 0 && senses.passive.is_none(),
            "passive lights require a new world"
        );
        let data = self.map.catalog();
        let kinds = data
            .item_ids()
            .filter_map(|id| {
                let def = data.item_definition(id)?;
                if def.kind != "GENERIC" || def.flags.contains("LITCIG") {
                    return None;
                }
                let power = def
                    .flags
                    .iter()
                    .filter_map(|flag| flag.strip_prefix("LIGHT_")?.parse::<u16>().ok())
                    .filter(|&power| power > 0)
                    .max()?;
                Some((data.item_kind(id)?, power))
            })
            .collect();
        senses.passive = Some(Lights {
            kinds,
            observed: Sources::default(),
        });
        self.observe();
        Ok(())
    }
}
