//! A migrant keeps its native map and spawn slot for regeneration, even
//! when it dies elsewhere. A local slot orders turns and identifies bodies.
mod hordes;
mod pursuit;
pub use hordes::HordeSighting;
pub(super) use hordes::Hordes;

use super::{ensure, Context, Deserialize, Lifecycle, Monster, Result, Serialize, World};
pub(super) use pursuit::Pursuit;
use std::collections::{BTreeMap, BTreeSet};

// A legal snapshot has at most 2^22 squares and at most one spawn on
// each square. Reserve the next range for visitors and reuse vacant slots.
const VISITOR: usize = 1 << 22;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Origin {
    zone: String,
    slot: usize,
    pub(super) born: u64,
}

pub(super) fn origin<'a>(
    visitors: &'a BTreeMap<usize, Origin>,
    id: &'a str,
    slot: usize,
    arrived: u64,
) -> (&'a str, usize, u64) {
    visitors
        .get(&slot)
        .map_or((id, slot, arrived), |v| (&v.zone, v.slot, v.born))
}

impl Lifecycle {
    /// Called after both endpoints are clear. The living actor, all prior
    /// transformations and previous revival counts move as one.
    pub(in crate::world) fn migrate(&mut self, from: &str, to: &str, actor: &mut Monster<'_>) {
        let source = self.zones.get_mut(from).expect("source population");
        let prior = actor.spawn_index;
        let home = source.visitors.remove(&prior).unwrap_or_else(|| Origin {
            zone: from.into(),
            slot: prior,
            born: source.born(prior),
        });
        let history = source.changed.remove(&prior);
        let target = self.zones.get_mut(to).expect("destination population");
        let next = if home.zone == to {
            home.slot
        } else {
            let slot = (VISITOR..)
                .find(|s| !target.visitors.contains_key(s))
                .expect("bounded visitors");
            target.visitors.insert(slot, home);
            slot
        };
        if let Some(fate) = history {
            debug_assert!(!fate.dead && fate.remains.is_none());
            target.changed.insert(next, fate);
        }
        actor.spawn_index = next;
        actor.clear_pursuit();
    }
}

impl<'a> World<'a> {
    /// Expose the regeneration identity, independent of current turn order.
    pub fn monster_origin(&self, actor: &Monster<'_>) -> (&str, usize) {
        self.monster_origin_in(self.active_zone(), actor)
    }

    /// A parked actor can be a visitor too. Look up its slot in the
    /// population of its current map before testing a mission target.
    pub(in crate::world) fn monster_origin_in<'b>(
        &'b self,
        id: &'b str,
        actor: &Monster<'_>,
    ) -> (&'b str, usize) {
        self.lifecycle
            .as_ref()
            .and_then(|s| s.zones.get(id))
            .and_then(|z| z.visitors.get(&actor.spawn_index))
            .map_or((id, actor.spawn_index), |v| (&v.zone, v.slot))
    }

    /// Validate every source before moving any regenerated actors. Never
    /// take a saved kind, original HP, held weapon or loot draw on trust.
    pub(in crate::world) fn route_original_monsters(
        &self,
        maps: &mut BTreeMap<&str, World<'a>>,
    ) -> Result<usize> {
        let Some(state) = &self.lifecycle else {
            return Ok(0);
        };
        let mut deployed = 0;
        let mut away = BTreeMap::<&str, BTreeSet<usize>>::new();
        let mut incoming = BTreeMap::<&str, Vec<Monster>>::new();
        for (dest, pop) in &state.zones {
            for (&slot, home) in &pop.visitors {
                if home.zone == hordes::ORIGIN {
                    ensure!(
                        (VISITOR..2 * VISITOR).contains(&slot)
                            && home.born == 0
                            && self.advanced_tactics_enabled(),
                        "invalid horde visitor"
                    );
                    let roster = state
                        .hordes
                        .as_ref()
                        .context("horde visitor without roster")?;
                    let actor = roster.original(self.map.catalog(), home.slot, slot)?;
                    incoming.entry(dest).or_default().push(actor);
                    deployed += 1;
                    continue;
                }
                let source = state
                    .zones
                    .get(&home.zone)
                    .context("unknown migrant origin")?;
                let spawned = source.spore_birth(home.slot).is_some()
                    || source.robot_birth(home.slot).is_some()
                    || source.offspring_birth(home.slot).is_some();
                // A mission reward has a high home slot. A led gift can
                // change levels within a native column even when it is
                // too small to ride across the surface frontier.
                let stair_pet = self.pet_stairs
                    && home.slot >= super::super::community::events::PET_SLOT
                    && maps
                        .get(home.zone.as_str())
                        .and_then(|w| w.map.native.as_ref())
                        .zip(maps.get(dest.as_str()).and_then(|w| w.map.native.as_ref()))
                        .is_some_and(|(a, b)| {
                            a.origin[..2] == b.origin[..2] && a.origin[2] != b.origin[2]
                        });
                ensure!(
                    self.advanced_tactics_enabled()
                        && home.zone != *dest
                        && (VISITOR..2 * VISITOR).contains(&slot)
                        && (home.slot < VISITOR
                            || spawned
                            || stair_pet
                            || (self.mounted_travel_enabled()
                                && home.slot >= super::super::community::events::PET_SLOT
                                && crate::overmap::RegionCoord::from_zone_id(&home.zone)
                                    .is_some()
                                && crate::overmap::RegionCoord::from_zone_id(dest).is_some()))
                        && source.born(home.slot) == home.born
                        && !self.is_retired(&home.zone, home.slot)
                        && away.entry(&home.zone).or_default().insert(home.slot),
                    "invalid or duplicate migrant origin"
                );
                let original = maps
                    .get(home.zone.as_str())
                    .filter(|world| {
                        !world
                            .map
                            .assignment
                            .as_ref()
                            .is_some_and(|s| s.targets.contains(&home.slot))
                    })
                    .and_then(|map| {
                        map.zombies
                            .binary_search_by_key(&home.slot, |m| m.spawn_index)
                            .ok()
                            .map(|index| &map.zombies[index])
                    })
                    .context("unknown migrant source")?;
                ensure!(
                    original.spawn_index == home.slot
                        && (home.slot < VISITOR
                            || spawned
                            || original
                                .mission_pet
                                .as_ref()
                                .is_some_and(|p| p.at >= home.born
                                    && (stair_pet || original.is_animal_mount()))),
                    "changed native spawn order"
                );
                let mut actor = original.clone();
                actor.spawn_index = slot;
                incoming.entry(dest).or_default().push(actor);
            }
        }
        for (id, slots) in away {
            maps.get_mut(id)
                .expect("verified source")
                .zombies
                .retain(|m| !slots.contains(&m.spawn_index));
        }
        for (id, actors) in incoming {
            let dest = maps.get_mut(id).context("unknown migration destination")?;
            dest.zombies.extend(actors);
            // Mission animals have high, stable slots above all visitors.
            dest.zombies.sort_unstable_by_key(|m| m.spawn_index);
        }
        Ok(deployed)
    }
}
