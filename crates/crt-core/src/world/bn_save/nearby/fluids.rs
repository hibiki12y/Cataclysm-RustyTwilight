//! BN overmaps hold the fluid grids: `fluid_grid_connections` rows of [local
//! OMT, offset, ...] and one `fluid_grid_storage` record for each grid, at its
//! smallest tile. A pipe that leaves the imported submaps is cut.

use super::{Abs, BnSave, Nearby};
use crate::world::settlement::{FluidOmt, NativeFluids};
use crate::Catalog;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Deserialize)]
pub(super) struct Record {
    pos: Abs,
    capacity_ml: i64,
    liquids: Vec<(String, i64)>,
}

#[derive(Default)]
pub(super) struct Grids {
    directed: BTreeSet<(FluidOmt, FluidOmt)>,
    stores: BTreeMap<FluidOmt, BTreeMap<String, u64>>,
}

fn tile(mx: i32, my: i32, [x, y, z]: Abs) -> Result<FluidOmt> {
    ensure!(
        (0..180).contains(&x) && (0..180).contains(&y) && (-10..=10).contains(&z),
        "invalid BN fluid tile"
    );
    Ok((mx * 180 + x, my * 180 + y, z))
}

impl Grids {
    pub(super) fn read(
        &mut self,
        [mx, my]: [i32; 2],
        connections: &[Vec<Abs>],
        storage: Vec<Record>,
        data: &Catalog,
        warnings: &mut BTreeSet<String>,
    ) -> Result<()> {
        for row in connections {
            let (&origin, offsets) = row.split_first().context("empty BN pipe row")?;
            let from = tile(mx, my, origin)?;
            // BN ignores an offset that is not a cardinal step.
            for &[dx, dy, dz] in offsets {
                let steps = dx
                    .unsigned_abs()
                    .saturating_add(dy.unsigned_abs())
                    .saturating_add(dz.unsigned_abs());
                if steps == 1 {
                    self.directed
                        .insert((from, (from.0 + dx, from.1 + dy, from.2 + dz)));
                }
            }
        }
        let mut seen = BTreeSet::new();
        for record in storage {
            let at = tile(mx, my, record.pos)?;
            ensure!(
                seen.insert(at) && record.capacity_ml >= 0,
                "invalid BN fluid record"
            );
            for (id, ml) in record.liquids {
                // BN drops an empty entry when it reads.
                let Some(ml) = u64::try_from(ml).ok().filter(|&ml| ml > 0) else {
                    continue;
                };
                let liquid = data.item_definition(&id).is_some_and(|d| {
                    d.count_by_charges && d.liquid && d.volume_ml > 0 && d.stack_size > 0
                });
                if !liquid {
                    warnings.insert("Unknown liquid in a BN fluid grid was omitted.".into());
                    continue;
                }
                let sum = self.stores.entry(at).or_default().entry(id).or_insert(0);
                *sum = sum.saturating_add(ml);
            }
        }
        Ok(())
    }

    /// Keep the grids of the imported tiles. A record moves to the smallest
    /// imported tile of its BN grid.
    pub(super) fn finish<'a>(
        mut self,
        areas: impl Iterator<Item = &'a Nearby>,
        warnings: &mut BTreeSet<String>,
    ) -> Option<NativeFluids> {
        let saved = super::wiring::nodes(areas);
        let saved: BTreeSet<FluidOmt> = saved.into_iter().map(|[x, y, z]| (x, y, z)).collect();
        let mut fluids = NativeFluids::default();
        let mut links = BTreeMap::<FluidOmt, Vec<FluidOmt>>::new();
        for &(a, b) in &self.directed {
            // A tile of an overmap that was not read has no row.
            if !self.directed.contains(&(b, a)) && saved.contains(&a) && saved.contains(&b) {
                warnings.insert("One-sided BN fluid pipes were disconnected.".into());
                continue;
            }
            links.entry(a).or_default().push(b);
            links.entry(b).or_default().push(a);
            if saved.contains(&a) && saved.contains(&b) {
                fluids.links.insert(if a < b { (a, b) } else { (b, a) });
            } else if saved.contains(&a) || saved.contains(&b) {
                warnings.insert("Fluid pipes outside the imported submaps were cut.".into());
            }
        }
        while let Some((at, store)) = self.stores.pop_first() {
            let mut grid = BTreeSet::from([at]);
            let mut queue = VecDeque::from([at]);
            while let Some(next) = queue.pop_front() {
                for &to in links.get(&next).into_iter().flatten() {
                    if grid.insert(to) {
                        queue.push_back(to);
                    }
                }
            }
            if let Some(&home) = grid.intersection(&saved).next() {
                let total = fluids.stores.entry(home).or_default();
                for (id, ml) in store {
                    let sum = total.entry(id).or_insert(0);
                    *sum = sum.saturating_add(ml);
                }
            }
        }
        (!fluids.is_empty()).then_some(fluids)
    }
}

impl BnSave {
    pub(in crate::world::bn_save) fn validate_fluids(&self) -> Result<()> {
        if let Some(fluids) = &self.fluids {
            ensure!(
                self.has_world()
                    && self.includes_floors()
                    && self.in_wave(crate::world::gates::B_FLUID_STORAGE),
                "invalid BN fluid grid coverage"
            );
            fluids.validate()?;
        }
        Ok(())
    }
}
