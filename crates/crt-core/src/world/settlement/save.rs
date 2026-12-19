//! Reapply construction edits to fresh maps before ordinary door deltas.
//! Never accept a different starting tile, unknown equipment, impossible
//! growth stage or more energy than the installed battery capacity.

use anyhow::{ensure, Context, Result};

use super::{point, Settlement, Site, Tile, World};
use crate::{Cell, Map};

impl World<'_> {
    pub(in crate::world) fn restore_settlement<'b>(
        &mut self,
        saved: Option<&Settlement>,
        ids: impl Iterator<Item = &'b str>,
    ) -> Result<()> {
        ensure!(
            self.settlement.is_some() == saved.is_some(),
            "incompatible settlement settings"
        );
        if let Some(saved) = saved {
            let current = self.settlement.as_ref().expect("enabled");
            ensure!(
                current.rules == saved.rules && saved.zones.keys().map(String::as_str).eq(ids),
                "settlement rules or zones changed"
            );
            self.settlement = Some(Settlement {
                calendar: current.calendar,
                ..saved.clone()
            });
        }
        Ok(())
    }

    pub(in crate::world) fn restore_site(
        &mut self,
        id: &str,
        map: &mut Map<'_>,
        now: u64,
    ) -> Result<()> {
        let Some(s) = &mut self.settlement else {
            return Ok(());
        };
        let site = s.zones.get_mut(id).context("unknown settlement zone")?;
        let len = u32::from(map.width()) * u32::from(map.height());
        let data = map.catalog();
        for (&i, edit) in &site.changes {
            ensure!(
                i < len && edit.current != edit.original,
                "invalid work site"
            );
            let p = point(map, i);
            ensure!(
                Tile::from(map.at(p).context("invalid work site")?) == edit.original,
                "original site changed"
            );
            let tile = Cell {
                terrain: data
                    .terrain(&edit.current.terrain)
                    .context("unknown built terrain")?,
                furniture: edit
                    .current
                    .furniture
                    .as_deref()
                    .map(|name| data.furniture(name).context("unknown installed furniture"))
                    .transpose()?,
            };
            map.rebuild_tile(p, tile);
        }
        for (&i, crop) in &site.crops {
            ensure!(
                i < len
                    && crop.expected(map, s.calendar, now) == Some(crop.stage)
                    && map
                        .at(point(map, i))
                        .and_then(|c| c.furniture)
                        .is_some_and(|f| f.id == crop.stage.furniture()),
                "invalid planted crop"
            );
        }
        if let Some(initial) = &map.conditions {
            // All operations drawing grid power cost time. The first
            // minute of generation cannot have happened at move zero.
            ensure!(
                now != 0 || site.stored_kj == initial.stored_kj(),
                "BN starting grid energy changed"
            );
        }
        site.devices = Site::scan(map).devices;
        ensure!(
            site.stored_kj <= site.capacity(),
            "grid energy exceeds capacity"
        );
        Ok(())
    }
}
