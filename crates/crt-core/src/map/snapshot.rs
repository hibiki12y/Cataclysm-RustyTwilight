//! Verify the generated map before applying a sparse list of door states.
//! Stored dimensions never drive allocation. The regenerated map bounds it.

use std::collections::BTreeSet;

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::{Cell, Map};
use crate::{fingerprint::Fingerprint, Point};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapDelta {
    width: u16,
    height: u16,
    initial: u64,
    changes: Vec<Change>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    position: Point,
    terrain: String,
    furniture: Option<String>,
}

fn ids(cell: Cell<'_>) -> (&str, Option<&str>) {
    (&cell.terrain.id, cell.furniture.map(|f| f.id.as_str()))
}

impl<'a> Map<'a> {
    /// FNV-1a with length-prefixed BN ids. No catalog-local indexes or
    /// machine-dependent hashes are embedded in the map fingerprint.
    fn initial_hash(&self) -> u64 {
        let mut hash = Fingerprint::new();
        for (i, &current) in self.cells.iter().enumerate() {
            let (ter, furn) = ids(*self.originals.get(&i).unwrap_or(&current));
            for id in [ter, furn.unwrap_or_default()] {
                hash.update(&(id.len() as u64).to_le_bytes());
                hash.update(id.as_bytes());
            }
        }
        // Keep the checksum of every legacy map, which has no placement stream.
        if !self.initial_fields.is_empty() {
            hash.record(&self.initial_fields)
                .expect("plain field placements");
        }
        if let Some(conditions) = &self.conditions {
            hash.record(conditions.as_ref()).expect("native conditions");
            // The legacy weather fingerprint omits ability-specific fields.
            for kind in [crate::FieldKind::Web, crate::FieldKind::FungalHaze] {
                if conditions.allows(kind) {
                    hash.record(&self.catalog().climate.fields[&kind])
                        .expect("field rules");
                }
            }
        }
        if let Some(src) = &self.native {
            hash.record(&(src.origin, src.offsets.iter().collect::<Vec<_>>()))
                .expect("native floor origin and temperature");
            if !src.sky.is_empty() {
                hash.record(&src.sky.iter().collect::<Vec<_>>())
                    .expect("saved BN ceilings");
            }
            if !src.bare.is_empty() {
                hash.record(&src.bare.iter().collect::<Vec<_>>())
                    .expect("saved BN roofs");
            }
            // Another counter or other materials are another map.
            if !src.sites.is_empty() {
                hash.record(src.sites.as_ref())
                    .expect("saved BN constructions");
            }
        }
        if let Some(lab) = self.lab {
            hash.record(&(self.elevation(), lab))
                .expect("laboratory floor");
        }
        hash.finish()
    }

    pub(crate) fn delta(&self) -> MapDelta {
        let changes = self
            .originals
            .keys()
            .map(|&i| {
                let width = usize::from(self.width);
                let position = Point {
                    x: (i % width) as u16,
                    y: (i / width) as u16,
                };
                let (terrain, furniture) = ids(self.cells[i]);
                Change {
                    position,
                    terrain: terrain.to_owned(),
                    furniture: furniture.map(str::to_owned),
                }
            })
            .collect();
        MapDelta {
            width: self.width,
            height: self.height,
            initial: self.initial_hash(),
            changes,
        }
    }

    /// Ask the gameplay door resolver rather than accepting an arbitrary
    /// catalog tile. A safe can replace furniture, and a door can replace terrain.
    fn reachable_door(&self, start: Cell<'a>, change: &Change) -> Option<Cell<'a>> {
        let target = (change.terrain.as_str(), change.furniture.as_deref());
        let mut seen = BTreeSet::from([ids(start)]);
        let mut queue = vec![start];
        while let Some(cell) = queue.pop() {
            for open in [true, false] {
                let Some(next) = self.door_transition(cell, open) else {
                    continue;
                };
                if seen.insert(ids(next)) {
                    if ids(next) == target {
                        return Some(next);
                    }
                    queue.push(next);
                }
            }
        }
        None
    }

    pub(crate) fn restore_delta(&mut self, saved: &MapDelta) -> Result<()> {
        ensure!(
            self.originals.is_empty()
                && saved.width == self.width
                && saved.height == self.height
                && saved.initial == self.initial_hash(),
            "zone map has changed"
        );
        ensure!(
            saved.changes.len() <= self.cells.len(),
            "too many tile changes"
        );
        let mut previous = None;
        for change in &saved.changes {
            let index = self.index(change.position).context("tile outside zone")?;
            ensure!(
                previous.map_or(true, |p| index > p),
                "unsorted or duplicate tile change"
            );
            let cell = self.cells[index];
            let next = self
                .reachable_door(cell, change)
                .context("invalid door transition")?;
            std::sync::Arc::make_mut(&mut self.cells)[index] = next;
            self.sync_passage(index);
            self.originals.insert(index, cell);
            previous = Some(index);
        }
        Ok(())
    }
}
