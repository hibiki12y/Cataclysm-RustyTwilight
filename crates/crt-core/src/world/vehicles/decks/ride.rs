//! The upper decks go where the lowest one goes. Each one meets what is on
//! its own floor, carries who stands on it, and leaves behind what lies on it
//! outside a cargo space, as in BN.
use super::super::{Vehicle, VehicleCatalog, World};
use crate::{overmap::Vertical, Point};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Who {
    Survivor,
    Npc(u32),
    Monster(usize),
}

/// Somebody on a deck.
struct Rider {
    who: Who,
    /// The deck by its place in [`Upstairs::decks`], and the mount on it.
    deck: usize,
    mount: [i16; 2],
}

/// The upper decks of a vehicle before it moves, with everybody on them.
pub(in crate::world::vehicles) struct Upstairs {
    decks: Vec<Vehicle>,
    riders: Vec<Rider>,
}

impl Upstairs {
    /// The highest deck that needs a floor, because someone rides on it.
    pub(super) fn top(&self) -> u8 {
        let levels = self.riders.iter().map(|r| self.decks[r.deck].level());
        levels.max().unwrap_or(0)
    }
}

/// What a vehicle ran into.
#[derive(Clone, Copy, Debug)]
pub(in crate::world::vehicles) struct Bump {
    /// The upper deck that hit it, or `None` for the lowest one.
    pub deck: Option<u32>,
    pub part: usize,
    pub at: Option<Point>,
}

impl Vehicle {
    /// This deck in the pose of another one, on the same floor as now.
    pub(super) fn posed_as(&self, base: &Self) -> Self {
        let mut deck = self.clone();
        (deck.origin, deck.facing, deck.speed) = (base.origin, base.facing, base.speed);
        deck
    }
}

impl World<'_> {
    /// The squares per turn that the wheels bear, less for a high load, as BN
    /// `vehicle::stability` scales the speeds of a vehicle with decks.
    pub(in crate::world::vehicles) fn rolling_limit(
        &self,
        v: &Vehicle,
        data: &VehicleCatalog,
    ) -> i8 {
        let limit = v.rolling_limit(data, self.map.catalog());
        if limit <= 1 || !v.has_decks() {
            return limit;
        }
        let share = 0.25 + 0.75 * f64::from(self.stability_of(v, data)) / 1000.0;
        ((f64::from(limit) * share).round() as i8).clamp(1, limit)
    }

    /// The stability of a vehicle in percent, 100 for one deck.
    pub fn vehicle_stability(&self, id: u32) -> Option<u8> {
        let base = self.vehicle(self.vehicle(id)?.base())?;
        let data = &self.fleet.as_ref()?.data;
        Some(((self.stability_of(base, data) + 5) / 10) as u8)
    }

    /// BN `vehicle::stability` in thousandths: the shorter side of the wheel
    /// base against the height of the mass, at four squares for each deck.
    fn stability_of(&self, base: &Vehicle, data: &VehicleCatalog) -> u32 {
        if !base.has_decks() {
            return 1000;
        }
        let supports = base
            .working(data)
            .filter(|(_, d)| d.has_flag("WHEEL") || d.has_flag("FLOATS"))
            .map(|(p, _)| p.offset);
        let Some((lo, hi)) = supports.fold(None, |span, [x, y]| {
            let (lo, hi) = span.unwrap_or(([x, y], [x, y]));
            let lo = [x.min(lo[0]), y.min(lo[1])];
            Some((lo, [x.max(hi[0]), y.max(hi[1])]))
        }) else {
            return 0;
        };
        let span = (hi[0] - lo[0]).min(hi[1] - lo[1]);
        let (mut total, mut lifted) = (0.0, 0.0);
        for deck in self.decks(base.id) {
            // The copy of a drive has newer parts than the record.
            let deck = if deck.id == base.id { base } else { deck };
            let mass = self.own_vehicle_mass_mg(deck, data) as f64;
            total += mass;
            lifted += mass * f64::from(deck.level());
        }
        let height = 4.0 * lifted / f64::max(total, 1.0);
        if height <= 0.0 {
            return 1000;
        }
        let stability = f64::from(span) / (2.0 * height);
        (stability.clamp(0.0, 1.0) * 1000.0).round() as u32
    }

    pub(in crate::world::vehicles) fn upper_decks(
        &self,
        base: u32,
    ) -> impl Iterator<Item = &Vehicle> + '_ {
        self.decks(base).filter(|d| d.is_upper_deck())
    }

    /// The squares over which the upper decks of `v` lie in its pose.
    pub(in crate::world::vehicles) fn high_squares<'w>(
        &'w self,
        v: &'w Vehicle,
    ) -> impl Iterator<Item = Point> + 'w {
        self.upper_decks(v.id)
            .flat_map(|deck| &deck.parts)
            .filter_map(|p| v.position(p.offset))
    }

    /// The first thing in the way of any deck between two poses.
    pub(in crate::world::vehicles) fn bump(
        &self,
        from: &Vehicle,
        to: &Vehicle,
        cost: &mut u16,
    ) -> Option<Bump> {
        let lowest = self.obstruction(from, to, cost).map(|(part, at)| Bump {
            deck: None,
            part,
            at,
        });
        if lowest.is_some() || !from.has_decks() {
            return lowest;
        }
        let ramp = self.on_ramp(from) || self.on_ramp(to);
        self.upper_decks(from.id).find_map(|deck| {
            let (old, new) = (deck.posed_as(from), deck.posed_as(to));
            self.deck_bump(&old, &new, ramp)
        })
    }

    /// A square on which an upper deck has no room in the pose of `v`.
    pub(in crate::world::vehicles) fn high_obstacle(&self, v: &Vehicle) -> Option<Option<Point>> {
        if !v.has_decks() {
            return None;
        }
        self.upper_decks(v.id).find_map(|deck| {
            self.zone_map(&deck.zone)?;
            let deck = deck.posed_as(v);
            let mut squares = deck
                .parts
                .iter()
                .map(|p| (p.offset, deck.position(p.offset)));
            let free = |mount, at| self.deck_passes(&deck.zone, &deck, mount, at, false);
            squares
                .find(|&(mount, at)| !at.is_some_and(|at| free(mount, at)))
                .map(|(_, at)| at)
        })
    }

    /// BN bends a vehicle over a ramp, so that its upper decks rise with the
    /// ground. Here the floor above a ramp does not stop them.
    pub(in crate::world::vehicles) fn on_ramp(&self, v: &Vehicle) -> bool {
        v.has_decks()
            && self.zone_map(&v.zone).is_some_and(|map| {
                v.parts
                    .iter()
                    .filter_map(|p| map.at(v.position(p.offset)?))
                    .any(|c| {
                        ["RAMP", "RAMP_UP", "RAMP_DOWN"]
                            .iter()
                            .any(|f| c.terrain.flags.contains(*f))
                    })
            })
    }

    fn deck_bump(&self, old: &Vehicle, new: &Vehicle, ramp: bool) -> Option<Bump> {
        // Only a visited floor can have anything on it. The map of the
        // lowest deck bounds the others too.
        self.zone_map(&old.zone)?;
        old.parts.iter().enumerate().find_map(|(part, p)| {
            let hit = |at| Bump {
                deck: Some(old.id),
                part,
                at,
            };
            let from = old.position(p.offset)?;
            let Some(to) = new.position(p.offset) else {
                return Some(hit(None));
            };
            from.line_to(to)
                .find(|&at| !self.deck_passes(&old.zone, old, p.offset, at, ramp))
                .map(|at| hit(Some(at)))
        })
    }

    /// Whether nothing on a visited floor stops a mount of an upper deck here.
    pub(in crate::world::vehicles) fn deck_passes(
        &self,
        zone: &str,
        deck: &Vehicle,
        mount: [i16; 2],
        at: Point,
        ramp: bool,
    ) -> bool {
        let rides = self
            .vehicle(deck.id)
            .is_some_and(|now| now.zone == zone && now.occupies(at));
        self.zone_map(zone)
            .is_some_and(|map| self.deck_ground(map, deck, mount, at, ramp))
            && self
                .vehicle_in_zone(zone, at)
                .map_or(true, |v| v.base() == deck.base())
            && (rides
                || self.npc_in_zone(zone, at).is_none()
                    && !self.monsters_in(zone).iter().any(|m| m.position == at))
    }

    /// BN `part_collision` for an upper deck: walls stop it, and so does the
    /// floor of a bridge over a mount that has a part right below it.
    pub(in crate::world::vehicles) fn deck_ground(
        &self,
        map: &crate::Map<'_>,
        deck: &Vehicle,
        mount: [i16; 2],
        at: Point,
        ramp: bool,
    ) -> bool {
        let Some(cell) = map.at(at) else {
            return false;
        };
        let flags = &cell.terrain.flags;
        let below = || {
            self.decks(deck.id)
                .any(|d| d.level() + 1 == deck.level() && d.parts.iter().any(|p| p.offset == mount))
        };
        self.open_for_deck(map, at)
            && (ramp || flags.contains("NO_FLOOR") || flags.contains("RAMP_DOWN") || !below())
    }

    /// The upper deck takes the blow that stops the vehicle. The answer is
    /// false for the floor of a bridge, which only stops it, as in BN.
    pub(in crate::world::vehicles) fn crash_deck(
        &mut self,
        bump: Bump,
        data: &VehicleCatalog,
        damage: u16,
    ) -> bool {
        let id = bump.deck.expect("an upper deck");
        let mut deck = self.vehicle(id).expect("a deck").clone();
        let zone = deck.zone.clone();
        if let Some(at) = bump.at {
            let wall = self
                .zone_map(&zone)
                .is_some_and(|m| !self.open_for_deck(m, at));
            let monster = self
                .monsters_in(&zone)
                .iter()
                .find(|m| m.position == at)
                .map(|m| m.spawn_index);
            let other = self
                .vehicle_in_zone(&zone, at)
                .filter(|v| v.base() != deck.base())
                .cloned();
            if let Some(slot) = monster {
                self.strike_parked_monster(&zone, slot, damage.saturating_mul(2));
            }
            let person = self.npc_in_zone(&zone, at).map(|n| n.id);
            if let Some(id) = person {
                self.hurt_npc(id, damage);
            }
            if let Some(mut other) = other {
                let hit = other.mount_at(at);
                if let Some(j) = other.parts.iter().position(|p| Some(p.offset) == hit) {
                    self.crash_vehicle(&mut other, data, j, damage);
                    let id = other.id;
                    *self.vehicle_mut(id) = other;
                }
            } else if !wall && monster.is_none() && person.is_none() {
                return false;
            }
        }
        self.crash_vehicle(&mut deck, data, bump.part, damage);
        *self.vehicle_mut(id) = deck;
        true
    }

    /// The lowest deck takes the blow, or only stops when an upper one did.
    pub(in crate::world::vehicles) fn crash_lowest(
        &mut self,
        v: &mut Vehicle,
        data: &VehicleCatalog,
        bump: Bump,
        damage: u16,
    ) {
        if bump.deck.is_none() {
            self.crash_vehicle(v, data, bump.part, damage);
        } else {
            v.halt(data, self.map.catalog());
        }
    }

    /// Whether the survivor is on any deck of this vehicle.
    pub fn is_aboard(&self, id: u32) -> bool {
        self.boarded_vehicle().is_some_and(|own| {
            own.id == id
                || own.has_decks() && self.vehicle(id).is_some_and(|v| v.base() == own.base())
        })
    }

    /// Where the survivor is while [`World::swap_floor`] shows another floor.
    pub(in crate::world::vehicles) fn rider_square(&self) -> Point {
        let own = self.boarded_vehicle().map(|v| v.zone.as_str());
        own.filter(|&zone| zone != self.active_zone())
            .and_then(|zone| self.zones.parked.get(zone))
            .map_or(self.player, |floor| floor.player)
    }

    /// Hurt a creature on any floor. Off the floor of the survivor it keeps
    /// its last point of health, because its death needs that floor.
    fn strike_parked_monster(&mut self, zone: &str, slot: usize, damage: u16) {
        let actors = if zone == self.active_zone() {
            Some(&mut self.zombies)
        } else {
            let parked = self.zones.parked.get_mut(zone);
            parked.map(|z| &mut Arc::make_mut(z).monsters)
        };
        let actors = actors.into_iter().flatten();
        for m in actors.filter(|m| m.spawn_index == slot) {
            m.hp = m.hp.saturating_sub(damage).max(1);
        }
    }

    /// Let the upper decks follow the new pose of the lowest one, with who is
    /// on them. What lies on them stays where it is and falls once no floor
    /// of a deck is under it.
    pub(in crate::world::vehicles) fn carry_decks(&mut self, base: &Vehicle) {
        if base.has_decks() {
            let upstairs = self.upstairs(base.id);
            self.land_decks(base, upstairs);
        }
    }

    /// The upper decks where they are now. Ask before the lowest deck leaves
    /// for another area, because the records of its decks leave with it.
    pub(in crate::world::vehicles) fn upstairs(&self, id: u32) -> Upstairs {
        let decks: Vec<_> = self.upper_decks(id).cloned().collect();
        let riders = decks.iter().enumerate();
        Upstairs {
            riders: riders.flat_map(|(i, v)| self.deck_riders(i, v)).collect(),
            decks,
        }
    }

    /// Put the decks over the new place of the lowest one.
    pub(in crate::world::vehicles) fn land_decks(
        &mut self,
        base: &Vehicle,
        Upstairs { decks, riders }: Upstairs,
    ) {
        let landed: Vec<_> = decks
            .iter()
            .map(|old| {
                let mut new = old.posed_as(base);
                if let Some(zone) = self.deck_zone(&base.zone, old.level()) {
                    new.zone = zone;
                }
                new
            })
            .collect();
        let moved = |old: &Vehicle, new: &Vehicle| {
            (old.origin, old.facing, &old.zone) != (new.origin, new.facing, &new.zone)
        };
        // On a ramp a deck takes the floor that the next one leaves. That is
        // why everybody was found before anybody moves.
        for Rider { who, deck, mount } in riders {
            let (old, new) = (&decks[deck], &landed[deck]);
            let stays = matches!(who, Who::Survivor) && old.zone != new.zone;
            if stays || !moved(old, new) || self.zone_map(&new.zone).is_none() {
                continue;
            }
            if let Some(at) = new.position(mount) {
                self.carry_rider(who, &old.zone, new.zone.clone(), at);
            }
        }
        for new in &landed {
            *self.vehicle_mut(new.id) = new.clone();
        }
        for (old, _) in decks
            .iter()
            .zip(&landed)
            .filter(|(old, new)| moved(old, new))
        {
            let mounts: std::collections::BTreeSet<_> = old
                .parts
                .iter()
                .filter_map(|p| old.position(p.offset))
                .map(|p| (p.y, p.x))
                .collect();
            let squares: Vec<_> = mounts.into_iter().map(|(y, x)| Point { x, y }).collect();
            self.let_fall(&old.zone, &squares);
        }
    }

    /// Everybody who stands on a deck. The square to which the survivor
    /// returns on a parked floor is one.
    fn deck_riders(&self, deck: usize, v: &Vehicle) -> Vec<Rider> {
        if self.zone_map(&v.zone).is_none() {
            return Vec::new();
        }
        let rider = |who, at: Point| {
            let mount = v.mount_at(at).filter(|_| v.occupies(at))?;
            Some(Rider { who, deck, mount })
        };
        let npcs = self
            .npcs()
            .filter(|n| n.zone == v.zone)
            .filter_map(|n| rider(Who::Npc(n.id), n.position));
        let monsters = self
            .monsters_in(&v.zone)
            .iter()
            .filter_map(|m| rider(Who::Monster(m.spawn_index), m.position));
        let survivor = if v.zone == self.active_zone() {
            self.player
        } else {
            self.zones.parked[&v.zone].player
        };
        let survivor = rider(Who::Survivor, survivor);
        npcs.chain(monsters).chain(survivor).collect()
    }

    fn carry_rider(&mut self, who: Who, from: &str, zone: String, at: Point) {
        let here = zone == self.active_zone();
        match who {
            Who::Npc(id) => {
                let n = self.npc_mut(id);
                n.zone = zone;
                n.position = at;
                self.clear_orders_for_seat(id, at);
            }
            Who::Survivor if here => self.player = at,
            Who::Survivor => {
                let floor = self.zones.parked.get_mut(&zone).expect("visited floor");
                Arc::make_mut(floor).player = at;
            }
            Who::Monster(slot) if from == zone => {
                let actors = if here {
                    &mut self.zombies
                } else {
                    let floor = self.zones.parked.get_mut(&zone).expect("visited floor");
                    &mut Arc::make_mut(floor).monsters
                };
                if let Some(m) = actors.iter_mut().find(|m| m.spawn_index == slot) {
                    m.position = at;
                }
            }
            Who::Monster(slot) => {
                self.rehouse_monster(from, slot, (&zone, at));
            }
        }
    }

    /// BN: what lies in the air falls to the first floor or deck below.
    pub(in crate::world) fn let_fall(&mut self, zone: &str, squares: &[Point]) {
        for &at in squares {
            let holds = |w: &Self, zone: &str| {
                w.zone_map(zone).and_then(|m| m.at(at)).map_or(true, |c| {
                    !c.terrain.flags.contains("NO_FLOOR") || w.deck_floor_at(zone, at)
                })
            };
            if holds(self, zone) {
                continue;
            }
            let mut lower = zone.to_owned();
            while let Some(next) = self.floor_past_ledge(&lower, Vertical::Down) {
                lower = next;
                if holds(self, &lower) {
                    break;
                }
            }
            if lower == zone {
                continue;
            }
            self.drop_ground((zone, at), (&lower, at));
            if self.bodies_can_fall(zone, at) {
                self.drop_bodies((zone, at), (&lower, at));
            }
        }
        self.invalidate_visibility();
    }

    /// Run a drive on the floor of the lowest deck while the survivor is on
    /// another one. Unlike [`World::with_parked_area`], that floor stays among
    /// the visited ones, because the upper decks move on it.
    pub(in crate::world::vehicles) fn swap_floor<T>(
        &mut self,
        zone: &str,
        f: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        let home = self.active_zone().to_owned();
        if home == zone {
            return Some(f(self));
        }
        self.exchange_floor(zone)?;
        self.refresh_vehicle_sight();
        let result = f(self);
        self.exchange_floor(&home).expect("just parked");
        self.refresh_vehicle_sight();
        Some(result)
    }

    pub(super) fn exchange_floor(&mut self, id: &str) -> Option<()> {
        let home = self.active_zone().to_owned();
        let mut floor = self.zones.parked.remove(id)?;
        let zone = Arc::make_mut(&mut floor);
        self.swap_area_contents(zone);
        std::mem::swap(&mut self.player, &mut zone.player);
        std::mem::swap(&mut self.charger, &mut zone.charger);
        std::mem::swap(&mut self.unplaced_monsters, &mut zone.unplaced);
        self.zones.active = Some(id.to_owned());
        self.swap_parked_fields(id);
        self.rename_parked_fields(id, &home);
        self.zones.parked.insert(home, floor);
        Some(())
    }
}
