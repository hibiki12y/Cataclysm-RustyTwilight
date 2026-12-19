//! A consumed tool proves which trap and footprint belong to a floor. Never
//! trust separate user-supplied trap IDs for each square of a blade assembly.
use super::{index, Area, Direction, Layout, Map, Point, World};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::traps) struct Installation {
    pub(super) instance: u64,
    pub(super) item: String,
    pub(super) buried: bool,
    pub(super) origin: Point,
    pub(super) center: Point,
    pub(super) started: u64,
    pub(super) elapsed: u32,
}

impl Installation {
    pub(super) fn layout<'a>(&self, map: &Map<'a>) -> Option<Layout<'a>> {
        map.at(self.origin)?;
        map.at(self.center)?;
        let def = map.catalog().item_definition(&self.item)?;
        let tool = def.trap_tool.as_ref()?;
        let setup = if self.buried {
            tool.bury.as_ref()?
        } else {
            &tool.surface
        };
        if setup.moves == 0
            || self.elapsed == 0
            || self.elapsed > setup.moves.saturating_mul(4)
            || def.count_by_charges
            || self.center == self.origin && !tool.allow_under_player
        {
            return None;
        }
        let target = if self.origin == self.center {
            self.origin
        } else {
            Direction::ALL
                .into_iter()
                .filter_map(|d| self.origin.neighbor(d))
                .find(|p| {
                    p.x.cmp(&self.origin.x) == self.center.x.cmp(&self.origin.x)
                        && p.y.cmp(&self.origin.y) == self.center.y.cmp(&self.origin.y)
                })?
        };
        let layout = Layout::at(map, self.origin, target, tool, setup)?;
        (layout.center == self.center).then_some(layout)
    }

    pub(in crate::world::traps) fn original<'a>(
        &self,
        map: &Map<'a>,
        at: Point,
    ) -> Option<&'a str> {
        self.layout(map)?
            .cells(map)
            .find(|(p, _)| *p == at)
            .map(|(_, trap)| trap.id.as_str())
    }
}

impl Area {
    pub(in crate::world::traps) fn restore_installations(
        &mut self,
        map: &Map,
        world: &World,
        ids: &mut crate::world::items::snapshot::Ids,
    ) -> Result<()> {
        if self.installed.is_empty() {
            return Ok(());
        }
        ensure!(world.trap_deployment_enabled(), "trap deployment disabled");
        let mut end = 0;
        let mut cells = BTreeSet::new();
        for entry in &self.installed {
            let layout = entry.layout(map).context("invalid deployed trap")?;
            ensure!(world.trap_removable(layout.inner), "disabled deployed trap");
            // All active and parked batches, nested objects, ammunition
            // and cargo have already reserved their ids in this index.
            ids.reserve(entry.instance, 1, world.items.last_id)?;
            ensure!(entry.started >= end, "overlapping trap setup times");
            end = entry
                .started
                .checked_add(u64::from(entry.elapsed))
                .context("trap time overflow")?;
            ensure!(end <= world.elapsed_moves(), "unfinished trap deployment");
            for (at, trap) in layout.cells(map) {
                let key = index(map, at);
                ensure!(cells.insert(key), "overlapping trap deployments");
                self.placed.insert(key, trap.id.clone());
            }
        }
        Ok(())
    }

    /// Keep spent footprints for disarm and wheel feedback until the next
    /// setup. A new deployment may reuse a square without reviving an older
    /// mapgen trap, carrying over a spent shotgun barrel, or growing a log.
    pub(super) fn retire_spent(&mut self, map: &Map) {
        for entry in std::mem::take(&mut self.installed) {
            let layout = entry.layout(map).expect("saved deployment");
            if !layout
                .cells(map)
                .all(|(at, _)| self.removed.binary_search(&index(map, at)).is_ok())
            {
                self.installed.push(entry);
                continue;
            }
            for (at, _) in layout.cells(map) {
                let key = index(map, at);
                if let Ok(i) = self.replaced.binary_search_by_key(&key, |r| r.0) {
                    self.replaced.remove(i);
                }
                if let Some(old) = map.initial_traps().iter().find(|t| t.position == at) {
                    self.placed.insert(key, old.id.into());
                } else {
                    self.placed.remove(&key);
                    self.removed
                        .remove(self.removed.binary_search(&key).expect("spent tile"));
                }
            }
        }
    }
}

impl World<'_> {
    /// A successful report names the actual center, which can be farther
    /// than the adjacent direction chosen for a multi-square trap.
    pub fn confirms_deployment(&self, center: Point, elapsed: u64) -> bool {
        self.trap_area()
            .and_then(|a| a.installed.last())
            .is_some_and(|entry| {
                entry.center == center
                    && entry.origin == self.player()
                    && u64::from(entry.elapsed) == elapsed
                    && entry.started.checked_add(elapsed) == Some(self.elapsed_moves())
            })
    }
}
