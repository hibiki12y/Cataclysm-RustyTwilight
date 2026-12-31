//! The floors that the upper decks of a vehicle lie on. A place without an
//! upper floor gets one when somebody goes up there, as stairs that a survivor
//! builds do: the roofs of the floor below, and open air.
use super::{
    super::{Vehicle, World},
    ride::Upstairs,
    Deck,
};
use crate::{
    overmap::{LevelCoord, RegionCoord, Vertical, SECTOR_SIZE},
    world::gates,
    MapLibrary, Point,
};
use anyhow::{ensure, Context, Result};

const TOP: i8 = 10;

fn has_stairs_up(map: &crate::Map<'_>) -> bool {
    (0..map.height())
        .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
        .any(|p| map.at(p).is_some_and(|c| Vertical::Up.available(c)))
}

impl World<'_> {
    /// The name of the floor so many levels above a visited one, which need
    /// not exist yet. Cellars and labs with floors of their own have none, and
    /// neither does a place whose next floor has another size.
    pub(in crate::world) fn zone_over(&self, zone: &str, levels: u8) -> Option<String> {
        let map = self.zone_map(zone)?;
        let z = map.elevation().checked_add(i8::try_from(levels).ok()?)?;
        if z > TOP {
            return None;
        }
        let id = if let Some(native) = &map.native {
            let [x, y, _] = native.origin;
            self.native_floor_name([x, y, i32::from(z)])?
        } else {
            let coord = LevelCoord::from_zone_id(zone)?;
            // The stairs of the valley lead to small floors of their own.
            if coord.region == RegionCoord::VALLEY && map.width() > SECTOR_SIZE {
                return None;
            }
            LevelCoord { z, ..coord }.zone_id()
        };
        let fits = |m: &crate::Map<'_>| (m.width(), m.height()) == (map.width(), map.height());
        self.zone_map(&id).map_or(true, fits).then_some(id)
    }

    /// The same for a deck that drives in. Under the open sky it always finds
    /// room, if need be over a floor that nobody can visit.
    pub(super) fn deck_zone(&self, zone: &str, levels: u8) -> Option<String> {
        self.zone_over(zone, levels).or_else(|| {
            let z = self.zone_map(zone)?.elevation();
            (z >= 0 && i32::from(z) + i32::from(levels) <= i32::from(TOP))
                .then(|| format!("{zone}+{levels}"))
        })
    }

    /// Whether the upper decks of `v` find room when it arrives in the pose
    /// and the zone of `next`, which need not have been visited.
    pub(in crate::world::vehicles) fn ensure_decks_fit(
        &self,
        next: &Vehicle,
        ramp: bool,
    ) -> Result<()> {
        if !next.has_decks() || self.zone_map(&next.zone).is_none() {
            return Ok(());
        }
        for deck in self.upper_decks(next.id) {
            let zone = self
                .deck_zone(&next.zone, deck.level())
                .context("no room for the upper deck")?;
            let deck = deck.posed_as(next);
            let free = self.zone_map(&zone).is_none()
                || deck.parts.iter().all(|p| {
                    deck.position(p.offset)
                        .is_some_and(|at| self.deck_passes(&zone, &deck, p.offset, at, ramp))
                });
            ensure!(free, "no room for the upper deck");
        }
        Ok(())
    }

    /// Bring the decks over the place of `next`, and make the floors for
    /// whoever stands on them. `maps` draws those of a BN world.
    pub(in crate::world::vehicles) fn bring_decks(
        &mut self,
        next: &Vehicle,
        upstairs: Upstairs,
        maps: Option<&MapLibrary>,
    ) -> Result<()> {
        for level in 1..=upstairs.top() {
            self.visit_floor_over(&next.zone, level, next.origin, maps, false)?;
        }
        self.land_decks(next, upstairs);
        Ok(())
    }

    /// Make sure that the floor so many levels above a visited one exists. The
    /// ones between must exist.
    pub(super) fn visit_floor_over(
        &mut self,
        zone: &str,
        level: u8,
        arrival: Point,
        maps: Option<&MapLibrary>,
        spawn_crew: bool,
    ) -> Result<()> {
        const CLOSED: &str = "the floor of the upper deck cannot be visited";
        let id = self.zone_over(zone, level).context(CLOSED)?;
        if self.zone_map(&id).is_some() {
            return Ok(());
        }
        let native = self.zone_map(zone).and_then(|m| m.native.as_ref());
        if let Some([x, y, z]) = native.map(|n| n.origin) {
            let origin = [x, y, z + i32::from(level)];
            self.draw_native_area(maps.context(CLOSED)?, origin)?;
        } else {
            let below = match level {
                0 | 1 => zone.to_owned(),
                _ => self.zone_over(zone, level - 1).context(CLOSED)?,
            };
            // Only the campaign can generate what a map describes.
            let described = self.zone_map(&below).map_or(true, has_stairs_up);
            ensure!(!described, CLOSED);
            self.swap_floor(&below, |w| w.raise_floor(Vertical::Up, None, arrival))
                .context(CLOSED)?
                .context(CLOSED)?;
        }
        ensure!(self.zone_map(&id).is_some(), CLOSED);
        if spawn_crew {
            self.spawn_upper_deck_monsters(&id)?;
        }
        Ok(())
    }

    /// Materialize shipboard monsters for any upper decks resting on a floor
    /// that was just created for the first time.
    fn spawn_upper_deck_monsters(&mut self, zone: &str) -> Result<()> {
        if !self.in_wave(gates::W_FLOATING_CARGO_SHIP)
            || self.on_practice_ground()
            || self.lifecycle.is_none()
        {
            return Ok(());
        }
        let deck_ids: Vec<u32> = self
            .fleet
            .iter()
            .flat_map(|f| &f.state.vehicles)
            .filter(|v| v.is_upper_deck() && v.zone == zone && v.folded_item.is_none())
            .map(|v| v.id)
            .collect();
        if deck_ids.is_empty() {
            return Ok(());
        }
        let seed = self.scenario_seed().unwrap_or(0);
        self.swap_floor(zone, |w| {
            for deck_id in deck_ids {
                w.spawn_deck_monsters(deck_id, seed)?;
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
    }

    /// The floor of the deck above the vehicle stairs under the survivor, if a
    /// map describes it and nobody has been there. The caller generates it.
    pub fn described_deck_floor(&self) -> Option<LevelCoord> {
        let id = self.vehicle_stairs(Vertical::Up)?.ok()?;
        let zone = &self.vehicle(id)?.zone;
        let described =
            self.map.native.is_none() && self.zone_map(zone).is_none() && has_stairs_up(&self.map);
        described.then(|| LevelCoord::from_zone_id(zone)).flatten()
    }

    /// Whether a floor over the ground is there because a vehicle has a deck
    /// on it, so that it needs no stairs of its own.
    pub(crate) fn floor_for_decks(&self, z: i32) -> bool {
        z > 0 && self.in_wave(gates::VEH_DECKS)
    }
}

impl World<'_> {
    /// Join the decks of a vehicle from BN, before the fleet is checked.
    pub(in crate::world) fn stack_imported_decks(
        &self,
        base: &mut Vehicle,
        decks: &mut [Vehicle],
    ) -> Result<()> {
        ensure!(
            self.in_wave(gates::VEH_DECKS) && !base.has_decks(),
            "a vehicle cannot get decks"
        );
        let above: Vec<_> = decks.iter().skip(1).map(|v| Some(v.id)).collect();
        for ((level, deck), above) in (1..).zip(&mut *decks).zip(above.into_iter().chain([None])) {
            deck.zone = self
                .deck_zone(&base.zone, level)
                .context("no floor above the vehicle")?;
            deck.systems.deck = Some(Deck {
                base: base.id,
                level,
                above,
                crew_spawned: false,
            });
        }
        base.systems.deck = decks.first().map(|deck| Deck {
            base: base.id,
            level: 0,
            above: Some(deck.id),
            crew_spawned: false,
        });
        Ok(())
    }
}
