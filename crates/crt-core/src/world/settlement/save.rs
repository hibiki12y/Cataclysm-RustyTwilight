//! Reapply construction edits to fresh maps before ordinary door deltas.
//! Never accept a different starting tile, unknown equipment, impossible
//! growth stage or more energy than the installed battery capacity.

use anyhow::{ensure, Context, Result};

use super::{overhead::Overhead, point, Settlement, Site, Tile, World};
use crate::{Cell, Map};

impl<'a> World<'a> {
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
                current.rules == saved.rules
                    && current.water_rolls.is_some() == saved.water_rolls.is_some()
                    && saved.zones.keys().map(String::as_str).eq(ids),
                "settlement rules or zones changed"
            );
            let networks = super::network::Networks::restore(
                current.networks.as_ref(),
                saved.networks.as_ref(),
                self.elapsed_moves,
            )?;
            self.settlement = Some(Settlement {
                networks,
                calendar: current.calendar,
                ..saved.clone()
            });
        }
        Ok(())
    }

    /// Repair an edit whose original tile was the result of a spell. Leave
    /// every other mismatch for the check below to refuse.
    fn repair_spell_edits(&mut self, id: &str, map: &mut Map<'a>, now: u64) {
        let Some(site) = self.settlement.as_ref().and_then(|s| s.zones.get(id)) else {
            return;
        };
        let suspects: Vec<_> = site
            .changes
            .iter()
            .filter_map(|(&i, edit)| {
                let old = Tile::from(map.at(point(map, i))?);
                (old != edit.original).then(|| (i, old, edit.original.clone()))
            })
            .collect();
        for (i, old, result) in suspects {
            let at = point(map, i);
            if !self.absorb_spells(id, map, now, at, |cell| Tile::from(cell) == result) {
                continue;
            }
            let site = self.settlement.as_mut().and_then(|s| s.zones.get_mut(id));
            let changes = &mut site.expect("checked site").changes;
            let edit = changes.get_mut(&i).expect("checked edit");
            edit.original = old;
            if edit.original == edit.current {
                changes.remove(&i);
            }
        }
    }

    pub(in crate::world) fn restore_site(
        &mut self,
        id: &str,
        map: &mut Map<'a>,
        now: u64,
    ) -> Result<()> {
        self.repair_spell_edits(id, map, now);
        let fluids = self.trap_scripts_enabled();
        let collapses = self.in_wave(super::smash::WAVE);
        let takedowns = self.takedowns_open();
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
        site.restore_overhead(map, collapses)?;
        ensure!(
            takedowns || site.erased.is_empty(),
            "erased sign before its rules"
        );
        for &i in &site.erased {
            ensure!(
                i < len && map.erase_sign(point(map, i)),
                "invalid erased sign"
            );
        }
        if takedowns {
            for (&i, overhead) in &site.overhead {
                map.open_sky(point(map, i), *overhead == Overhead::Open);
            }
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
        // Legacy saves keep one balance per floor. Network saves keep
        // the aggregate empty and validate each bank against BN below.
        // A parked floor's local clock can still be zero long after its
        // batteries have supplied power through a link to another floor.
        if let Some(initial) = map.conditions.as_ref().filter(|_| s.networks.is_none()) {
            ensure!(
                now != 0 || site.stored_kj == initial.stored_kj(),
                "BN starting grid energy changed"
            );
        }
        site.check_tanks(map, fluids && now > 0)?;
        site.devices = Site::scan(map).devices;
        site.validate_banks(map, s.networks.is_some(), self.elapsed_moves)?;
        ensure!(
            site.stored_kj <= site.capacity(),
            "grid energy exceeds capacity"
        );
        Ok(())
    }
}
