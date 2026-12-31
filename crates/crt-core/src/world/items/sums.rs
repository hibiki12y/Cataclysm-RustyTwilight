//! What the bag and single squares hold in all: weight, volume and number.
//! Rules ask for these sums many times a turn, so they are kept until an item
//! changes. A move of one item from place to place only adds and subtracts it.
//! Nothing here is saved, and every answer equals a new count.
use std::{
    ops::{Deref, DerefMut},
    sync::{Mutex, PoisonError},
};

use super::World;
use crate::{world::Wave, Point};

/// A value that counts how often somebody could have changed it.
#[derive(Clone, Debug, Default)]
pub(super) struct Tracked<T> {
    value: T,
    changes: u64,
}

impl<T> Tracked<T> {
    pub(super) fn into_inner(self) -> T {
        self.value
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changes = self.changes.wrapping_add(1);
        &mut self.value
    }
}

/// Differs whenever anything changed that the size of an item depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    batches: (u64, u64),
    nested: u64,
    ammo: u64,
    native: u64,
    portions: u64,
    /// The rules that size an item. They change only while a world is set up.
    wave: Option<Wave>,
    gun_mods: bool,
}

impl World<'_> {
    /// Transient stamp tracking changes that can alter cargo item dimensions.
    pub(in crate::world) fn cargo_size_stamp(&self) -> (u64, u64, u64, u64, usize) {
        let items = &self.items;
        (
            items.nested.rev(),
            items.ammo.changes,
            items.native.changes,
            items.portions.changes,
            items.cargo.len(),
        )
    }

    pub(super) fn stamp(&self) -> Stamp {
        let items = &self.items;
        Stamp {
            batches: items.batches.revision(),
            nested: items.nested.rev(),
            ammo: items.ammo.changes,
            native: items.native.changes,
            portions: items.portions.changes,
            wave: self.wave(),
            gun_mods: self.gun_mods_enabled(),
        }
    }
}

/// Where outer items of the active map are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Bag,
    Square(Point),
}

impl From<Option<Point>> for Place {
    fn from(position: Option<Point>) -> Self {
        position.map_or(Self::Bag, Self::Square)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::world) struct Sum {
    pub(in crate::world) weight_mg: u64,
    pub(in crate::world) volume_ml: u64,
    pub(in crate::world) units: usize,
}

impl Sum {
    pub(super) fn add(self, other: Self) -> Self {
        Self {
            weight_mg: self.weight_mg.saturating_add(other.weight_mg),
            volume_ml: self.volume_ml.saturating_add(other.volume_ml),
            units: self.units + other.units,
        }
    }

    /// None if a sum that reached its limit cannot tell what is left.
    pub(super) fn without(self, other: Self) -> Option<Self> {
        let known = self.weight_mg < u64::MAX && self.volume_ml < u64::MAX;
        known.then_some(Self {
            weight_mg: self.weight_mg.checked_sub(other.weight_mg)?,
            volume_ml: self.volume_ml.checked_sub(other.volume_ml)?,
            units: self.units.checked_sub(other.units)?,
        })
    }
}

/// The sums of a few places, all of the same moment.
#[derive(Clone, Debug)]
struct Known {
    stamp: Stamp,
    places: Vec<(Place, Sum)>,
}

/// More places than one transfer asks about.
const MOST_PLACES: usize = 4;

#[derive(Debug, Default)]
pub(super) struct Sums(Mutex<Option<Known>>);

impl Clone for Sums {
    fn clone(&self) -> Self {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Self(Mutex::new(known.clone()))
    }
}

impl Sums {
    fn get(&self, stamp: Stamp, place: Place) -> Option<Sum> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let places = &known.as_ref().filter(|k| k.stamp == stamp)?.places;
        places
            .iter()
            .find(|(p, _)| *p == place)
            .map(|&(_, sum)| sum)
    }

    fn put(&self, stamp: Stamp, place: Place, sum: Sum) {
        let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = match &mut *known {
            Some(known) if known.stamp == stamp => known,
            other => other.insert(Known {
                stamp,
                places: Vec::new(),
            }),
        };
        if known.places.len() == MOST_PLACES {
            known.places.remove(0);
        }
        known.places.push((place, sum));
    }

    /// Adjust a cached square sum in place without recounting every item on the tile.
    pub(super) fn replace_on_square(
        &mut self,
        before: Stamp,
        now: Stamp,
        at: Point,
        removed: Sum,
        added: Sum,
    ) {
        let known = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        let Some(known) = known.as_mut().filter(|k| k.stamp == before) else {
            return;
        };
        known.stamp = now;
        let target = Place::Square(at);
        known.places.retain_mut(|(place, sum)| {
            if *place != target {
                return true;
            }
            let Some(left) = sum.without(removed) else {
                return false;
            };
            *sum = left.add(added);
            true
        });
    }

    /// Something of this size went from one place to the other, and nothing
    /// else changed in between.
    fn moved(&mut self, went: &Moved, now: Stamp, to: Option<Place>) {
        let known = self.0.get_mut().unwrap_or_else(PoisonError::into_inner);
        let Some(known) = known.as_mut().filter(|k| k.stamp == went.stamp) else {
            return;
        };
        known.stamp = now;
        known.places.retain_mut(|(place, sum)| {
            let left = if went.from == Some(*place) {
                sum.without(went.size)
            } else {
                Some(*sum)
            };
            let Some(mut left) = left else {
                return false;
            };
            if to == Some(*place) {
                left = left.add(went.size);
            }
            *sum = left;
            true
        });
    }
}

/// An item that is about to leave its place. None is a cargo hold.
pub(super) struct Moved {
    stamp: Stamp,
    from: Option<Place>,
    size: Sum,
    /// It has a part in the clock of the food.
    pub(super) ages: bool,
}

impl World<'_> {
    /// The size of these also depends on creatures and vehicles.
    pub(super) fn sizes_vary(&self) -> bool {
        let live = |id| {
            let kind = self.map.catalog().item_kind(id);
            kind.and_then(|kind| self.items.quantities.get(&kind))
                .is_some_and(|q| q.total > 0)
        };
        !self.carriers.is_empty() || live("chicken_cage") || live("generic_folded_vehicle")
    }

    fn count_at(&self, place: Place) -> Sum {
        let one = |id| self.outer_size(id);
        match place {
            Place::Bag => self
                .items
                .carried_batch_entries()
                .map(|(first, batch)| {
                    let (weight_mg, volume_ml) =
                        self.physical_dimensions(first, batch.kind, batch.count, batch.contents);
                    Sum {
                        weight_mg,
                        volume_ml,
                        units: usize::from(batch.units()),
                    }
                })
                .fold(Sum::default(), Sum::add),
            Place::Square(at) => self
                .ground_instances_at(at)
                .map(|item| one(item.id))
                .fold(Sum::default(), Sum::add),
        }
    }

    pub(super) fn outer_size(&self, id: u64) -> Sum {
        self.instance(id).map_or_else(Sum::default, |item| {
            let (weight_mg, volume_ml) = self.dimensions(item);
            Sum {
                weight_mg,
                volume_ml,
                units: 1,
            }
        })
    }

    fn sum_at(&self, place: Place) -> Sum {
        if self.sizes_vary() {
            return self.count_at(place);
        }
        let stamp = self.stamp();
        if let Some(sum) = self.items.sums.get(stamp, place) {
            debug_assert_eq!(sum, self.count_at(place), "stale sum of {place:?}");
            return sum;
        }
        let sum = self.count_at(place);
        #[cfg(test)]
        tests::COUNTS.with(|counts| counts.set(counts.get() + 1));
        self.items.sums.put(stamp, place, sum);
        sum
    }

    /// Everything carried, with the volume of what is worn and wielded.
    pub(in crate::world) fn carried_sum(&self) -> Sum {
        self.sum_at(Place::Bag)
    }

    pub(in crate::world) fn square_sum(&self, at: Point) -> Sum {
        self.sum_at(Place::Square(at))
    }

    /// Floor-local batch revision (survives `change_ground` swaps unchanged).
    pub(super) fn ground_rev(&self) -> u64 {
        self.items.batches.revision().1
    }

    /// Seed the cached sum for `at` at the current stamp so subsequent
    /// `square_load` / `transfer_space` calls stay O(1) across area swaps.
    pub(super) fn seed_square_sum(&mut self, at: Point, sum: Sum) {
        if self.sizes_vary() {
            return;
        }
        let stamp = self.stamp();
        debug_assert_eq!(sum, self.count_at(Place::Square(at)), "seeded stale sum");
        self.items.sums.put(stamp, Place::Square(at), sum);
    }

    /// Return the already-cached sum for `at` without triggering a recount.
    pub(super) fn cached_square_sum(&self, at: Point) -> Option<Sum> {
        if self.sizes_vary() {
            return None;
        }
        self.items.sums.get(self.stamp(), Place::Square(at))
    }

    /// Look at an item before it changes its place. [`World::arrived`] has to
    /// follow the change at once.
    pub(super) fn leaving(&self, id: u64) -> Moved {
        let outer = self.items.batch(id).map(|(_, batch)| batch);
        let batch = outer.or_else(|| self.items.cargo.get(&id).copied());
        let size = if outer.is_some() {
            self.outer_size(id)
        } else {
            let (weight_mg, volume_ml) = self.cargo_dimensions(id).unwrap_or_default();
            Sum {
                weight_mg,
                volume_ml,
                units: 1,
            }
        };
        Moved {
            stamp: self.stamp(),
            from: outer.map(|batch| batch.position.into()),
            size,
            ages: batch.map_or(true, |batch| self.food_in(id, &batch)),
        }
    }

    /// The item went to a place, or into a hold if there is none.
    pub(super) fn arrived(&mut self, went: &Moved, to: Option<Place>) {
        let now = self.stamp();
        self.items.sums.moved(went, now, to);
        if !went.ages {
            self.items.keep_food_clock(went.stamp.batches, now.batches);
        }
    }

    /// Put one unit of the bag or the active map on a square or into the bag.
    pub(in crate::world) fn put_unit(&mut self, id: u64, to: Option<Point>) {
        let went = self.leaving(id);
        self.items.isolate(id);
        self.items.move_batch_to(id, to);
        if to.is_none() {
            self.items.native.set_dropped(id, None);
        }
        self.arrived(&went, Some(to.into()));
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::*;
    use crate::{
        catalog::checkout, world::items::ammunition::Load, Calendar, LiquidStack, MapSpec,
        Survivor, TransferPlace, TransferWhat,
    };

    thread_local! {
        /// How often a whole place was counted.
        pub(super) static COUNTS: Cell<usize> = const { Cell::new(0) };
    }

    const HERE: Point = Point { x: 1, y: 0 };
    const SIDE: Point = Point { x: 2, y: 0 };

    fn world() -> World<'static> {
        let data = checkout::data();
        let spec: MapSpec =
            serde_json::from_value(json!({"rows":["...."],"fill_ter":"t_floor"})).unwrap();
        let mut w = World::new(spec.build(data).unwrap(), HERE).unwrap();
        w.set_survivor(Survivor::new(data)).unwrap();
        w.enable_wave(Wave::CURRENT).unwrap();
        w.enable_injuries().unwrap();
        w.enable_needs().unwrap();
        w.enable_environment(Calendar::new(0, 12, 14).unwrap(), 42)
            .unwrap();
        w.enable_food_temperature().unwrap();
        w.set_manual_pickup(true);
        w
    }

    fn give(w: &mut World<'static>, id: &str) -> u64 {
        w.give_starting_item(checkout::data().item_kind(id).unwrap())
            .unwrap()
    }

    /// What: a long transfer counts the bag and the squares a fixed number of
    /// times, however many items move.
    /// Why: each item takes game time, and each turn asks for the load. A new
    /// count each time made the time grow with the square of the items.
    /// How: move 20 and then 80 rags over the floor, into the bag and out
    /// again, and compare the number of counts.
    #[test]
    fn a_longer_transfer_counts_no_place_more_often() {
        let counts = |rags: usize| {
            let mut w = world();
            // The bag has no limit.
            w.set_manual_pickup(false);
            for _ in 0..rags {
                w.place_single_by_id(SIDE, "rag").unwrap();
            }
            let (side, here) = (TransferPlace::Ground(SIDE), TransferPlace::Ground(HERE));
            let bag = TransferPlace::Bag;
            [(side, here), (here, bag), (bag, side)].map(|(from, to)| {
                COUNTS.with(|counts| counts.set(0));
                let report = w.transfer(from, TransferWhat::Everything, to).unwrap();
                assert_eq!(report.moved as usize, rags, "{from:?}");
                COUNTS.with(Cell::get)
            })
        };
        assert_eq!(counts(20), counts(80));
    }

    /// What: the kept sums equal a new count after every kind of change.
    /// Why: a stale sum would let the survivor carry too much, or too little.
    /// How: ask for all sums, change one thing, and compare them with a count.
    /// Each step changes another store that the size of an item depends on.
    #[test]
    fn kept_sums_follow_every_change() {
        type Step = (&'static str, fn(&mut World<'static>, [u64; 4]));
        let steps: [Step; 11] = [
            ("take off the floor", |w, [rock, ..]| w.put_unit(rock, None)),
            ("put down", |w, [rock, ..]| w.put_unit(rock, Some(SIDE))),
            ("wield", |w, [_, gun, ..]| w.items.weapon = Some(gun)),
            ("load", |w, [_, gun, ..]| {
                let ammo = checkout::data().item_kind("9mm").unwrap();
                w.items.ammo.loads.insert(gun, Load { ammo, rounds: 5 });
            }),
            ("fill", |w, [_, _, bottle, _]| {
                w.items.isolate(bottle).contents = Some(LiquidStack {
                    id: 1000,
                    kind: checkout::data().item_kind("water_clean").unwrap(),
                    charges: 1,
                    poison: 0,
                    marks: Default::default(),
                });
            }),
            ("use ammunition", |w, [.., nails]| {
                w.items.portions.insert(nails, 3);
            }),
            ("nest", |w, [_, _, bottle, nails]| w.nest(nails, bottle)),
            ("change type", |w, [_, _, bottle, _]| {
                let can = checkout::data().item_kind("can_medium").unwrap();
                w.items.retype(bottle, can);
            }),
            ("into a hold", |w, [rock, ..]| w.shelve(rock)),
            ("drop", |w, [_, _, bottle, _]| {
                w.put_unit(bottle, Some(HERE))
            }),
            ("new item", |w, _| {
                w.place_single_by_id(SIDE, "anvil").unwrap();
            }),
        ];
        let places = [Place::Bag, Place::Square(HERE), Place::Square(SIDE)];
        let mut w = world();
        let rock = w.place_single_by_id(SIDE, "rock").unwrap();
        let rest = ["glock_19", "bottle_plastic", "nail"].map(|id| give(&mut w, id));
        let ids = [rock, rest[0], rest[1], rest[2]];
        for (name, change) in steps {
            for place in places {
                w.sum_at(place);
            }
            change(&mut w, ids);
            for place in places {
                assert_eq!(w.sum_at(place), w.count_at(place), "{name}: {place:?}");
            }
            w.items.assert_partition();
        }
    }

    /// What: the kept sums stay right for a gun on a strap, wherever it is.
    /// Why: such a gun leaves the bag for the body and the hands, and its
    /// size changes with its parts. No other item goes all these ways.
    /// How: fit the strap, wear the gun from the hands and from the bag, take
    /// it in hand and off, drop it, pick it up and take the strap off again.
    /// Compare the sums with a new count after each step.
    #[test]
    fn kept_sums_follow_a_gun_on_a_strap() {
        use crate::Action::*;
        let mut w = world();
        w.enable_combat().unwrap();
        w.enable_ranged().unwrap();
        w.prepare_gun_mods().unwrap();
        let [pack, gun, strap] = ["backpack", "m4a1", "shoulder_strap"].map(|id| give(&mut w, id));
        let down = Drop {
            id: gun,
            count: 1,
            position: HERE,
        };
        let steps = [
            (ToggleInstance(pack), "Worn"),
            (ToggleInstance(gun), "Wielded"),
            (InstallGunMod(strap), "GunModInstalled"),
            (Wear(gun), "Worn"),
            (Wear(gun), "Removed"),
            (Wear(gun), "Worn"),
            (Wield(gun), "Wielded"),
            (Wear(gun), "Worn"),
            (down, "Dropped"),
            (Pickup(gun), "PickedUp"),
            (ToggleInstance(gun), "Wielded"),
            (RemoveGunMod(strap), "GunModRemoved"),
        ];
        for (action, expected) in steps {
            w.sum_at(Place::Bag);
            w.sum_at(Place::Square(HERE));
            let outcome = format!("{:?}", w.apply(action));
            assert!(outcome.starts_with(expected), "{action:?}: {outcome}");
            for place in [Place::Bag, Place::Square(HERE)] {
                assert_eq!(w.sum_at(place), w.count_at(place), "{action:?}: {place:?}");
            }
            w.items.assert_partition();
        }
    }
}
