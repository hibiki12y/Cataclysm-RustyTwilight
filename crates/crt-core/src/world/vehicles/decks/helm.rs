//! Driving from an upper deck. BN lets the controls of any deck drive. Here
//! the wheels, the roads and the borders belong to the lowest deck, so a drive
//! runs on its floor and with its record, as if the driver sat there. Before
//! the clock runs on, the driver is back upstairs.
use super::super::{Vehicle, VehicleCatalog, World};
use crate::{MapLibrary, Point};
use anyhow::{Context, Result};
use std::sync::Arc;

/// The controls on an upper deck while a drive runs on the lowest one.
#[derive(Clone, Debug)]
pub(in crate::world::vehicles) struct Helm {
    deck: u32,
    mount: [i16; 2],
    from: String,
    ground_paused_at: u64,
    ground_field_at: Option<u64>,
    crossed: bool,
}

impl World<'_> {
    /// The deck with the controls, while a drive from upstairs runs.
    fn helm(&self) -> Option<(&Vehicle, [i16; 2])> {
        let helm = self.fleet.as_ref()?.helm.as_ref()?;
        Some((self.vehicle(helm.deck)?, helm.mount))
    }

    /// Before `transition` switches senses from the wheels floor `old` to the
    /// destination floor, park the upper deck's live senses under its own name
    /// and pull `old`'s parked senses into `here`.
    pub(in crate::world) fn sync_helm_senses(&mut self, old: &str) {
        let Some(from) = self
            .fleet
            .as_mut()
            .and_then(|f| f.helm.as_mut())
            .filter(|h| !h.crossed)
            .map(|h| {
                h.crossed = true;
                h.from.clone()
            })
        else {
            return;
        };
        self.swap_parked_senses(old, &from);
    }

    /// Whether the driver of `v` still has working controls: those upstairs
    /// for a drive from there, else those on `mount` of `v`.
    pub(in crate::world::vehicles) fn helm_steers(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
        mount: [i16; 2],
    ) -> bool {
        let animal = self.in_wave(crate::world::gates::VEH_ANIMAL_ENGINE);
        self.helm().map_or_else(
            || v.steers_with_animal(data, mount, animal),
            |(v, at)| v.steers_with_animal(data, at, animal),
        )
    }

    /// Whether the driver upstairs wears a seat belt, for a drive from there.
    pub(in crate::world::vehicles) fn helm_belt(&self, data: &VehicleCatalog) -> Option<bool> {
        let (v, mount) = self.helm()?;
        Some(v.belted(data, mount))
    }

    /// A drive needs a square of the lowest deck for the driver. The nearest
    /// free one, because somebody can sit right below.
    fn footing_at_wheels(&self, base: &Vehicle) -> Option<Point> {
        let squares = || base.parts.iter().filter_map(|p| base.position(p.offset));
        let far = |p: &Point| {
            let away = p.x.abs_diff(self.player.x).max(p.y.abs_diff(self.player.y));
            (away, p.y, p.x)
        };
        let taken = |p: &Point| {
            self.npc_in_zone(&base.zone, *p).is_some()
                || self
                    .monsters_in(&base.zone)
                    .iter()
                    .any(|m| m.position == *p)
        };
        squares()
            .filter(|p| !taken(p))
            .min_by_key(far)
            .or_else(|| squares().min_by_key(far))
    }

    /// Go to the floor of the wheels for a drive, if the driver sits upstairs.
    /// The answer is the record that a drive moves.
    pub(in crate::world::vehicles) fn go_to_wheels(&mut self) -> Result<Option<u32>> {
        let Some(own) = self
            .boarded_vehicle()
            .filter(|v| v.is_upper_deck() && !self.passenger_only())
        else {
            return Ok(None);
        };
        let from = self.active_zone().to_owned();
        let mount = own.mount_at(self.player).context("driver seat lost")?;
        let deck = own.id;
        let base = self.lowest_deck(deck).context("missing lowest deck")?;
        let (id, zone) = (base.id, base.zone.clone());
        let at = self.footing_at_wheels(base).context("driver seat lost")?;
        let ground_paused_at = self
            .zones
            .parked
            .get(&zone)
            .map_or(self.elapsed_moves, |z| z.paused_at);
        let ground_field_at = self.parked_field_time(&zone);
        self.exchange_floor(&zone).context("driver seat lost")?;
        if let Some(parked) = self.zones.parked.get_mut(&from) {
            Arc::make_mut(parked).paused_at = self.elapsed_moves;
        }
        self.note_parked_zone(&from, self.elapsed_moves);
        self.player = at;
        let fleet = self.fleet.as_mut().expect("aboard");
        fleet.state.boarded = Some(id);
        fleet.helm = Some(Helm {
            deck,
            mount,
            from,
            ground_paused_at,
            ground_field_at,
            crossed: false,
        });
        self.refresh_vehicle_sight();
        Ok(Some(id))
    }

    /// Let the driver act on the floor of the wheels, with the record that has
    /// them. `act` can go back upstairs itself, before it lets the clock run.
    pub(in crate::world::vehicles) fn at_helm<T>(
        &mut self,
        id: u32,
        maps: Option<&MapLibrary>,
        act: impl FnOnce(&mut Self, u32) -> Result<T>,
    ) -> Result<T> {
        let upstairs = self
            .boarded_vehicle()
            .is_some_and(|v| v.is_upper_deck() && !self.passenger_only());
        if !upstairs || !self.is_aboard(id) {
            return act(self, id);
        }
        let mut next = self.clone();
        let Some(base) = next.go_to_wheels()? else {
            return act(self, id);
        };
        let result = act(&mut next, base)?;
        next.leave_wheels(maps)?;
        *self = next;
        Ok(result)
    }

    /// Back to the controls upstairs, wherever that deck is now. `maps` draws
    /// the new floor of a BN world.
    pub(in crate::world::vehicles) fn leave_wheels(
        &mut self,
        maps: Option<&MapLibrary>,
    ) -> Result<()> {
        let fleet = self.fleet.as_mut();
        let Some(Helm {
            deck,
            mount,
            from,
            ground_paused_at,
            ground_field_at,
            crossed,
        }) = fleet.and_then(|fleet| fleet.helm.take())
        else {
            return Ok(());
        };
        let v = self.vehicle(deck).context("missing upper deck")?;
        let at = v.position(mount).context("driver seat lost")?;
        let base = self.lowest_deck(deck).expect("a deck");
        let (level, ground) = (v.level(), base.zone.clone());
        for level in 1..=level {
            self.visit_floor_over(&ground, level, at, maps, false)?;
        }
        // The visit can give the floor its name.
        self.sync_decks();
        let zone = self.vehicle(deck).expect("a deck").zone.clone();
        let parked_ground = self.active_zone().to_owned();
        self.exchange_floor(&zone).context("driver seat lost")?;
        self.wake_offscreen(&zone);
        if crossed {
            if let Some(parked) = self.zones.parked.get_mut(&parked_ground) {
                Arc::make_mut(parked).paused_at = self.elapsed_moves;
            }
            self.note_parked_zone(&parked_ground, self.elapsed_moves);
            if self.zones.parked.contains_key(&parked_ground) {
                self.begin_offscreen(parked_ground.clone());
            }
            if zone != from {
                if let Some(parked) = self.zones.parked.get_mut(&from) {
                    Arc::make_mut(parked).paused_at = self.elapsed_moves;
                }
                self.note_parked_zone(&from, self.elapsed_moves);
                if self.zones.parked.contains_key(&from) {
                    self.begin_offscreen(from.clone());
                }
            }
            self.swap_parked_senses(&zone, &parked_ground);
        } else {
            let max_rally = ground_paused_at.saturating_add(60 * u64::from(crate::MOVES_PER_TURN));
            let rallied_now = self.zones.parked.get(&parked_ground).is_some_and(|p| {
                p.monsters
                    .iter()
                    .any(|m| m.rally_destination(max_rally).is_some())
            });
            if let Some(parked) = self.zones.parked.get_mut(&parked_ground) {
                Arc::make_mut(parked).paused_at = if rallied_now {
                    self.elapsed_moves
                } else {
                    ground_paused_at
                };
            }
            match ground_field_at {
                Some(t) => self.note_parked_zone(&parked_ground, t),
                None => self.clear_parked_timestamp(&parked_ground),
            }
        }
        self.player = at;
        let state = &mut self.fleet.as_mut().expect("aboard").state;
        if state.boarded.is_some() {
            state.boarded = Some(deck);
        }
        self.refresh_vehicle_sight();
        if crossed {
            self.rebuild_senses();
            self.observe();
        }
        Ok(())
    }
}
