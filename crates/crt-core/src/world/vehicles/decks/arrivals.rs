//! People and creatures that BN saved on an upper deck. BN writes no floor of
//! open air, so the import first finds them a place on the lowest deck. As
//! soon as the world can draw the floor above, they go back to their squares.
use super::super::{boarding::squares_per_second, Vehicle, World};
use crate::{community::Duty, world::zones::Crossing, MapLibrary, Point};
use anyhow::{ensure, Context, Result};

type Abs = [i32; 3];

const STAYS: &str =
    "The floor of an upper vehicle deck cannot be made here. Whoever was there starts on the lowest deck.";
const ENGINE: &str = "Saved vehicle engine turned off. No usable driver or drive power.";

/// What the vehicle did with its driver upstairs.
#[derive(Clone, Copy, Debug, Default)]
pub(in crate::world) struct Drive {
    pub engine_on: bool,
    /// In cm/s, 0 if the vehicle slid, fell or flew.
    pub velocity: i32,
    pub locked: bool,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::world) enum Rider {
    /// With the vehicle that was under control, if any.
    Survivor(Option<Drive>),
    Resident(i32),
    Creature,
}

/// Somebody who waits on the lowest deck, and the square in the save.
#[derive(Clone, Copy, Debug)]
pub(in crate::world) struct Waiting {
    pub who: Rider,
    pub now: Abs,
    pub saved: Abs,
}

impl World<'_> {
    /// Send them back up. The answers name in English who could not go, for
    /// the warnings of the import.
    pub(in crate::world) fn send_waiting_up(
        &mut self,
        mut waiting: Vec<Waiting>,
        maps: Option<&MapLibrary>,
    ) -> Vec<&'static str> {
        let mut told = Vec::new();
        // Who made room on the lowest deck gets the square back at the end.
        // The survivor goes after the others, so that nobody pursues them.
        waiting.sort_by_key(|w| {
            let survivor = matches!(w.who, Rider::Survivor(_));
            (w.saved[2] == w.now[2], survivor)
        });
        for rider in waiting {
            let mut next = self.clone();
            if rider.saved[2] == rider.now[2] {
                if next.step_back(rider).is_ok() {
                    *self = next;
                }
                continue;
            }
            match next.send_up(rider, maps) {
                Ok(engine) => {
                    *self = next;
                    told.extend(engine);
                }
                Err(_) => {
                    told.push(STAYS);
                    if matches!(rider.who, Rider::Survivor(Some(d)) if d.engine_on) {
                        told.push(ENGINE);
                    }
                }
            }
        }
        told
    }
}

fn square(map: &crate::Map<'_>, [x, y, _]: Abs) -> Option<Point> {
    let [left, top, _] = map.native.as_ref()?.origin;
    let at = Point {
        x: u16::try_from(x - left).ok()?,
        y: u16::try_from(y - top).ok()?,
    };
    map.at(at).map(|_| at)
}

impl World<'_> {
    /// Somebody made room on the lowest deck and goes back.
    fn step_back(&mut self, Waiting { who, now, saved }: Waiting) -> Result<()> {
        let (zone, from) = self.saved_square(now).context("unknown square")?;
        let (_, at) = self.saved_square(saved).context("unknown square")?;
        ensure!(self.deck_square_is_empty(&zone, at), "no place");
        match who {
            Rider::Resident(id) => {
                let id = self.saved_resident(id)?;
                self.npc_mut(id).position = at;
                let own = self.boarded_vehicle().map(|v| v.base());
                let v = self.vehicle_in_zone(&zone, at).context("no vehicle")?;
                let mount = v.mount_at(at).context("no mount")?;
                let data = self.fleet.as_ref().expect("a vehicle").data.clone();
                let seat = own == Some(v.base())
                    && (0..v.parts.len()).any(|i| v.native_seat(&data, i, at, true));
                let seats = &mut self.fleet.as_mut().expect("a vehicle").state.passengers;
                if seats.remove(&id).is_some() && seat {
                    seats.insert(id, mount);
                }
            }
            Rider::Creature => {
                let slot = self.saved_creature(&zone, from)?;
                let actors = self.actors_mut(&zone).context("no such floor")?;
                let actor = actors.iter_mut().find(|m| m.spawn_index == slot);
                actor.context("unknown creature")?.position = at;
            }
            Rider::Survivor(_) => {}
        }
        Ok(())
    }

    fn saved_square(&self, at: Abs) -> Option<(String, Point)> {
        self.visited_zones().find_map(|zone| {
            let map = self.zone_map(zone)?;
            let at = square(map, at).filter(|_| i32::from(map.elevation()) == at[2])?;
            Some((zone.to_owned(), at))
        })
    }

    fn saved_resident(&self, id: i32) -> Result<u32> {
        let template = format!("bn_resident_{id}");
        let found = self.npcs().find(|n| n.template == template);
        Ok(found.context("unknown resident")?.id)
    }

    fn saved_creature(&self, zone: &str, at: Point) -> Result<usize> {
        let found = self.monsters_in(zone).iter().find(|m| m.position == at);
        Ok(found.context("unknown creature")?.spawn_index)
    }

    /// The upper deck at a square of the save.
    fn saved_deck(&self, saved: Abs) -> Option<(&Vehicle, Point)> {
        let fleet = &self.fleet.as_ref()?.state;
        fleet.vehicles.iter().find_map(|v| {
            let base = fleet.get(v.base()).filter(|_| v.is_upper_deck())?;
            let map = self.zone_map(&base.zone)?;
            let at = square(map, saved)?;
            let floor = i32::from(map.elevation()) + i32::from(v.level());
            (floor == saved[2] && v.occupies(at)).then_some((v, at))
        })
    }

    fn send_up(
        &mut self,
        Waiting { who, now, saved }: Waiting,
        maps: Option<&MapLibrary>,
    ) -> Result<Option<&'static str>> {
        let (deck, at) = self.saved_deck(saved).context("no such deck")?;
        let deck = deck.clone();
        let base = self.vehicle(deck.base()).context("no lowest deck")?.clone();
        for level in 1..=deck.level() {
            self.visit_floor_over(&base.zone, level, at, maps, false)?;
        }
        self.ensure_decks_fit(&base, false)?;
        let map = self.zone_map(&deck.zone).context("no such floor")?;
        ensure!(
            self.vehicle_foothold(map, &deck, at).is_some()
                && self.deck_square_is_empty(&deck.zone, at),
            "no place upstairs"
        );
        match who {
            Rider::Resident(id) => {
                let id = self.saved_resident(id)?;
                let state = &mut self.fleet.as_mut().expect("a deck").state;
                state.passengers.remove(&id);
                self.move_to_floor(id, deck.zone, at);
            }
            Rider::Creature => {
                let (from, here) = self.saved_square(now).context("unknown square")?;
                let slot = self.saved_creature(&from, here)?;
                self.rehouse_monster(&from, slot, (&deck.zone, at))
                    .context("no lifecycle")?;
            }
            Rider::Survivor(drive) => return self.survivor_goes_up(&base, &deck, at, drive),
        }
        Ok(None)
    }

    fn survivor_goes_up(
        &mut self,
        base: &Vehicle,
        deck: &Vehicle,
        at: Point,
        drive: Option<Drive>,
    ) -> Result<Option<&'static str>> {
        let state = &mut self.fleet.as_mut().expect("a deck").state;
        state.boarded = None;
        let passengers = std::mem::take(&mut state.passengers);
        state.passenger_only = false;
        // Nobody follows: everybody already is where BN had them.
        let followers: Vec<_> = self
            .npcs()
            .filter(|n| n.duty == Duty::Follow)
            .map(|n| n.id)
            .collect();
        for &id in &followers {
            self.npc_mut(id).duty = Duty::Guard;
        }
        self.transition(
            &deck.zone,
            None,
            Some(at),
            Some(Crossing {
                driver: None,
                deck: Some(deck.id),
                from: at,
                to: at,
            }),
        )?;
        for id in followers {
            self.npc_mut(id).duty = Duty::Follow;
        }
        let data = self.fleet.as_ref().expect("a deck").data.clone();
        let steers = drive.filter(|d| !d.locked && deck.native_controls(&data, at));
        let power = steers.is_some() && self.drive_source(base, &data, 2).is_some();
        let engine_on = power && steers.is_some_and(|d| d.engine_on);
        let speed = match steers.filter(|_| engine_on) {
            Some(d) => squares_per_second(d.velocity, self.rolling_limit(base, &data)),
            None => 0,
        };
        let sits = (0..deck.parts.len()).any(|i| deck.native_seat(&data, i, at, true));
        let state = &mut self.fleet.as_mut().expect("a deck").state;
        if steers.is_some() || sits {
            state.boarded = Some(deck.id);
            state.passenger_only = steers.is_none();
            state.passengers = passengers;
        }
        let lowest = self.vehicle_mut(base.id);
        lowest.engine_on = engine_on;
        lowest.speed = speed;
        self.sync_decks();
        Ok((drive.is_some_and(|d| d.engine_on) && !engine_on).then_some(ENGINE))
    }
}
