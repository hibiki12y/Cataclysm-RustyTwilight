//! Reapply construction edits to fresh maps before ordinary door deltas.
//! Never accept a different starting tile, unknown equipment, impossible
//! growth stage or more energy than the installed battery capacity.

use anyhow::{ensure, Context, Result};

use super::{
    gates, growable, overhead::Overhead, point, Fertilizer, Settlement, Site, Tile, World, SECOND,
};
use crate::{catalog::ActiveSpecial, Map};

/// Compare the saved crops with those of the fresh world from the import. A
/// crop of the import can only disappear, or give its square to a sown one.
fn check_crops(fresh: &Settlement, saved: &Settlement, fertilizer: bool) -> Result<()> {
    for (id, zone) in &saved.zones {
        let start = fresh.zones.get(id);
        for (i, crop) in &zone.crops {
            let first = start.and_then(|s| s.crops.get(i));
            // The token of a BN plant is in the import, or nowhere. A plant of
            // the import or a sown one can get fertilizer in play.
            let imported = crop.fertilizer == Some(Fertilizer::Imported);
            let token = match (crop.before, first) {
                (Some(_), Some(first)) => {
                    first.fertilizer == crop.fertilizer || first.fertilizer.is_none() && !imported
                }
                _ => !imported,
            };
            ensure!(
                token && (crop.fertilizer.is_none() || fertilizer),
                "invalid fertilizer of a crop"
            );
            let ok = match (crop.before, first) {
                (Some(before), Some(first)) => {
                    first.before == Some(before)
                        && first.seed == crop.seed
                        && first.planted_at == crop.planted_at
                }
                (Some(_), None) => false,
                // Sowing takes 30 s before the seed goes into the soil.
                (None, Some(first)) if first.before.is_some() => crop.planted_at >= 30 * SECOND,
                (None, _) => true,
            };
            ensure!(ok, "BN crop changed");
        }
    }
    Ok(())
}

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
            check_crops(current, saved, self.in_wave(crate::world::gates::W_FORAGE))?;
            let networks = super::network::Networks::restore(
                current.networks.as_ref(),
                saved.networks.as_ref(),
                self.elapsed_moves,
                self.in_wave(crate::world::gates::MISC_INSTRUMENTS_WIRING),
            )?;
            let fluid_networks =
                super::fluid::FluidNetworks::restore(saved.fluid_networks.as_ref(), self)?;
            let mut restored = Settlement {
                networks,
                fluid_networks,
                calendar: current.calendar,
                ..saved.clone()
            };
            let start = self.elapsed_moves == 0;
            let allow_bare = self.map.native.is_none()
                && (self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_STAIRS)
                    || self.in_wave(gates::ITEMS_CONSTRUCTION_LEVELS_RAMPS));
            for (id, site) in &mut restored.zones {
                ensure!(
                    allow_bare || site.bare().is_none(),
                    "bare floor requires stair or ramp construction rules"
                );
                let Some(fresh) = current.zones.get(id) else {
                    continue;
                };
                site.imported = fresh
                    .crops
                    .iter()
                    .filter_map(|(&i, crop)| crop.before.map(|_| i))
                    .collect();
                // The fresh world has caught up the same way.
                ensure!(
                    !start
                        || !self.in_wave(gates::B_ACTIVE_TILES)
                        || site.banks == fresh.banks && site.timers == fresh.timers,
                    "changed initial grid state"
                );
                site.start_timers.clone_from(&fresh.start_timers);
                site.start_changes.clone_from(&fresh.changes);
            }
            self.settlement = Some(restored);
        }
        Ok(())
    }

    /// Take the edits of the start off the fresh map. The saved ones, which
    /// include them unless they were undone in play, go on top of the original.
    fn undo_start_edits(&mut self, id: &str, map: &mut Map<'a>) -> Result<()> {
        let site = self.settlement.as_mut().and_then(|s| s.zones.get_mut(id));
        let Some(site) = site else {
            return Ok(());
        };
        let data = map.catalog();
        for (i, edit) in std::mem::take(&mut site.start_changes) {
            let at = point(map, i);
            map.rebuild_tile(at, edit.original.cell(data)?);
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

    #[cfg(test)]
    pub(in crate::world) fn restore_site(
        &mut self,
        id: &str,
        map: &mut Map<'a>,
        now: u64,
    ) -> Result<()> {
        self.restore_site_edits(id, map, now)?;
        self.finish_site_restore(id, map, now)
    }

    /// Apply saved settlement edits, overhead marks, and erased signs before
    /// `restore_spell_terrain` replays later spell furniture/terrain changes.
    pub(in crate::world) fn restore_site_edits(
        &mut self,
        id: &str,
        map: &mut Map<'a>,
        now: u64,
    ) -> Result<()> {
        self.undo_start_edits(id, map)?;
        self.repair_spell_edits(id, map, now);
        self.check_site_works(id, map)?;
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
            map.rebuild_tile(p, edit.current.cell(data)?);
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
        Ok(())
    }

    /// Validate crops, tanks, scanned fixture caches, battery banks, timers,
    /// and grid energy capacity once both site edits and spell terrain have
    /// been replayed onto `map`.
    pub(in crate::world) fn finish_site_restore(
        &mut self,
        id: &str,
        map: &Map<'a>,
        now: u64,
    ) -> Result<()> {
        let fluids = self.trap_scripts_enabled();
        let taint = self.in_wave(gates::B_TAINTED_FOOD);
        let active_tiles = self.in_wave(gates::B_ACTIVE_TILES);
        let second = self.elapsed_moves / super::SECOND;
        let Some(s) = &mut self.settlement else {
            return Ok(());
        };
        let site = s.zones.get_mut(id).context("unknown settlement zone")?;
        let len = u32::from(map.width()) * u32::from(map.height());
        for (&i, crop) in &site.crops {
            ensure!(
                crop.taint.is_none() || taint && crop.before.is_none(),
                "invalid taint of a crop"
            );
            ensure!(
                i < len && crop.expected(map, s.calendar, now) == Some(crop.stage),
                "invalid planted crop"
            );
            let here = map.at(point(map, i)).and_then(|c| c.furniture);
            let grown = match crop.before {
                None => map.catalog().furniture(crop.stage.furniture()),
                // BN's own chain, from what the square had before the edits.
                Some(_) => {
                    let original = match site.changes.get(&i) {
                        Some(edit) => edit.original.furniture.as_deref(),
                        None => here.map(|f| f.id.as_str()),
                    };
                    original
                        .and_then(|id| map.catalog().furniture(id))
                        .and_then(|from| crop.furniture(map.catalog(), from, crop.stage))
                }
            };
            ensure!(
                here.zip(grown).is_some_and(|(a, b)| a.id == b.id),
                "invalid planted crop"
            );
        }
        // Whatever removes a crop also changes its furniture, so a plant of
        // the import without a record was damaged.
        for &i in &site.imported {
            ensure!(
                site.crops.contains_key(&i)
                    || !(i < len
                        && map
                            .at(point(map, i))
                            .and_then(|c| c.furniture)
                            .is_some_and(|f| growable(map.catalog(), f))),
                "BN crop changed"
            );
        }
        // Legacy saves keep one balance per floor. Network saves keep
        // the aggregate empty and validate each bank against BN below.
        // A parked floor's local clock can still be zero long after its
        // batteries have supplied power through a link to another floor.
        let native_grid = s.networks.as_ref().is_some_and(|n| !n.is_local());
        if let Some(initial) = map.conditions.as_ref().filter(|_| !native_grid) {
            ensure!(
                now != 0 || site.stored_kj == initial.stored_kj(),
                "BN starting grid energy changed"
            );
        }
        site.check_tanks(map, fluids && now > 0)?;
        let scanned = Site::scan(map);
        site.devices = scanned.devices;
        site.countdowns = scanned.countdowns;
        site.fluid_tanks = scanned.fluid_tanks;
        site.fluid_rules = scanned.fluid_rules;
        site.validate_banks(map, native_grid, self.elapsed_moves, active_tiles)?;
        ensure!(
            site.timers.iter().all(|(i, &end)| {
                active_tiles
                    && native_grid
                    && end > second
                    && matches!(site.countdowns.get(i), Some(ActiveSpecial::Countdown { seconds, .. })
                        if end <= second + u64::from(*seconds)
                            || site.start_timers.get(i) == Some(&end))
            }),
            "invalid countdown state"
        );
        ensure!(
            site.stored_kj <= site.capacity(),
            "grid energy exceeds capacity"
        );
        Ok(())
    }
}
