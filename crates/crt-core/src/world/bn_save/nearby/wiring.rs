//! Overmaps store electrical links as [local OMT, offset, ...] rows. A
//! single OMT already includes all four of its submaps. A wire to an
//! unloaded endpoint must never supply the local side with power.
use super::{Abs, BnSave, Nearby};
use crate::world::settlement::Wiring;
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

pub(super) fn nodes<'a>(areas: impl Iterator<Item = &'a Nearby>) -> BTreeSet<Abs> {
    areas
        .flat_map(|area| {
            let [x, y, z] = area.origin;
            area.chunks.iter().map(move |c| {
                [
                    x / 24 + i32::from(c.at.x / 24),
                    y / 24 + i32::from(c.at.y / 24),
                    z,
                ]
            })
        })
        .collect()
}

pub(super) struct Connections {
    saved: BTreeSet<Abs>,
    origins: BTreeSet<Abs>,
    directed: BTreeSet<[Abs; 2]>,
}

impl Connections {
    pub(super) fn new<'a>(areas: impl Iterator<Item = &'a Nearby>) -> Self {
        Self {
            saved: nodes(areas),
            origins: BTreeSet::new(),
            directed: BTreeSet::new(),
        }
    }

    pub(super) fn read(
        &mut self,
        mx: i32,
        my: i32,
        rows: &[Vec<Abs>],
        warnings: &mut BTreeSet<String>,
    ) -> Result<()> {
        for row in rows {
            let ([x, y, z], offsets) = row.split_first().context("empty BN wire row")?;
            ensure!(
                (0..180).contains(x) && (0..180).contains(y) && (-10..=10).contains(z),
                "invalid BN wire origin"
            );
            let from = [mx * 180 + x, my * 180 + y, *z];
            if !self.saved.contains(&from) {
                continue;
            }
            ensure!(
                self.origins.insert(from) && offsets.len() <= 6,
                "duplicate BN grid node or excess wires"
            );
            for [dx, dy, dz] in offsets {
                ensure!(
                    dx.unsigned_abs()
                        .saturating_add(dy.unsigned_abs())
                        .saturating_add(dz.unsigned_abs())
                        == 1,
                    "non-cardinal BN power line"
                );
                let to = [from[0] + dx, from[1] + dy, from[2] + dz];
                if self.saved.contains(&to) {
                    ensure!(self.directed.insert([from, to]), "duplicate BN power line");
                } else {
                    warnings
                        .insert("Power connections outside the imported submaps were cut.".into());
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(self, warnings: &mut BTreeSet<String>) -> Wiring {
        let mut links = vec![];
        for &[a, b] in &self.directed {
            if !self.directed.contains(&[b, a]) {
                warnings.insert("One-sided BN power connections were disconnected.".into());
            } else if a < b {
                links.push([a, b]);
            }
        }
        Wiring {
            nodes: self.saved,
            links,
        }
    }
}

impl BnSave {
    pub fn includes_power_networks(&self) -> bool {
        self.wiring.is_some()
    }

    pub(in crate::world::bn_save) fn validate_wiring(&self) -> Result<()> {
        if let Some(w) = &self.wiring {
            ensure!(
                self.has_world()
                    && self.includes_floors()
                    && self.includes_missions()
                    && w.nodes == nodes(self.native_areas()),
                "invalid BN power network coverage"
            );
            w.validate()?;
        }
        Ok(())
    }
}
