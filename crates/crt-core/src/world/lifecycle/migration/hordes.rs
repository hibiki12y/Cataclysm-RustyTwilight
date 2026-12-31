//! Wandering packs. The native roster is regenerated once per
//! campaign. A member lives in exactly one pack or in one zone as a visitor.
//! Dead visitors stay there for ordinary corpse, revival and loot handling.
mod actors;
mod movement;
mod roster;
mod sightings;
#[cfg(test)]
mod tests;
mod underground;

use super::{
    ensure, Context, Deserialize, Lifecycle, Monster, Origin, Result, Serialize, World, VISITOR,
};
use crate::{
    overmap::{Frontier, RegionCoord, RegionKind},
    random::Random,
    Catalog, Item, Map, Point, Season, MOVES_PER_TURN,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub use sightings::{HordeSighting, OvermapHorde};
use underground::Tunnels;

pub(in crate::world::lifecycle) const ORIGIN: &str = "horde";
const PERIOD: u64 = 150 * MOVES_PER_TURN as u64;
const LIMIT: usize = 1024;
// One frontier region is two 12-square submaps on each axis. The original
// valley has a larger local map and uses the same four approach quadrants.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
struct Submap(i64, i64);

impl Submap {
    fn center(r: RegionCoord) -> Self {
        Self(2 * i64::from(r.x), 2 * i64::from(r.y))
    }
    fn region(self) -> RegionCoord {
        RegionCoord::new(self.0.div_euclid(2) as i32, self.1.div_euclid(2) as i32)
    }
    fn at(r: RegionCoord, map: &Map, p: Point) -> Self {
        let origin = Self::center(r);
        Self(
            origin.0 + i64::from(p.x >= map.width() / 2),
            origin.1 + i64::from(p.y >= map.height() / 2),
        )
    }
    fn valid(self) -> bool {
        i32::try_from(self.0.div_euclid(2)).is_ok() && i32::try_from(self.1.div_euclid(2)).is_ok()
    }
    fn distance(self, other: Self) -> u64 {
        let dx = self.0.abs_diff(other.0) as f64;
        let dy = self.1.abs_diff(other.1) as f64;
        dx.hypot(dy) as u64
    }
}

fn at_surface(z: &i8) -> bool {
    *z == 0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pack {
    pos: Submap,
    /// The floor, which a pack never leaves. Only a pack below ground saves it.
    #[serde(default, skip_serializing_if = "at_surface")]
    z: i8,
    target: Submap,
    interest: u8,
    city: bool,
    members: Vec<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::lifecycle) struct Hordes {
    rules: u64,
    rolls: Random,
    packs: Vec<Pack>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    wounded: BTreeMap<u16, u16>,
    /// Only a game that started with the rules of wave 1 has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    underground: Option<underground::Underground>,
    #[serde(skip)]
    roster: Arc<Vec<roster::Entry>>,
}

impl Hordes {
    fn below(&self) -> &[Pack] {
        self.underground.as_ref().map_or(&[], |u| &u.packs)
    }
}

impl Lifecycle {
    pub(in crate::world::lifecycle) fn restored_hordes(
        &self,
        initial: &Self,
        now: u64,
    ) -> Result<Option<Hordes>> {
        ensure!(
            self.hordes.as_ref().map(|h| h.rules) == initial.hordes.as_ref().map(|h| h.rules),
            "horde rules changed"
        );
        let Some(saved) = &self.hordes else {
            return Ok(None);
        };
        let fresh = initial.hordes.as_ref().expect("checked horde rules");
        match (&saved.underground, &fresh.underground) {
            (Some(below), Some(origin)) => {
                let tunnels = Tunnels::new(Frontier::new(initial.seed), self.zones.keys());
                below.check(origin, &tunnels)?;
            }
            (below, origin) => ensure!(
                below.is_none() && origin.is_none(),
                "changed underground hordes"
            ),
        }
        ensure!(
            saved
                .packs
                .iter()
                .all(|p| p.z == 0 && p.pos.distance(p.target) <= 32),
            "invalid wandering horde"
        );
        let mut assigned = BTreeSet::new();
        for pack in saved.packs.iter().chain(saved.below()) {
            ensure!(
                pack.pos.valid()
                    && pack.target.valid()
                    && (15..=100).contains(&pack.interest)
                    && !pack.members.is_empty()
                    && pack.members.windows(2).all(|v| v[0] < v[1]),
                "invalid wandering horde"
            );
            for &uid in &pack.members {
                ensure!(
                    fresh.roster.get(usize::from(uid)).is_some() && assigned.insert(uid),
                    "unknown or duplicate roaming monster"
                );
            }
        }
        for (&uid, &hp) in &saved.wounded {
            ensure!(
                assigned.contains(&uid) && hp != 0 && hp < fresh.roster[usize::from(uid)].hp,
                "invalid roaming health"
            );
        }
        for population in self.zones.values() {
            for source in population.visitors.values().filter(|v| v.zone == ORIGIN) {
                ensure!(
                    source.slot < fresh.roster.len() && assigned.insert(source.slot as u16),
                    "unknown or duplicate horde origin"
                );
            }
        }
        ensure!(assigned.len() == fresh.roster.len(), "missing horde member");
        if now == 0 {
            let waits = |saved: &[Pack], fresh: &[Pack]| {
                saved.len() == fresh.len()
                    && saved
                        .iter()
                        .zip(fresh)
                        .all(|(a, b)| a.members == b.members && a.pos == b.pos)
            };
            ensure!(
                saved.wounded.is_empty()
                    && waits(&saved.packs, &fresh.packs)
                    && waits(saved.below(), fresh.below()),
                "premature horde movement"
            );
        }
        Ok(Some(Hordes {
            roster: Arc::clone(&fresh.roster),
            ..saved.clone()
        }))
    }
}

impl World<'_> {
    /// Enable wandering in a fresh campaign with ordinary perception,
    /// combat and the same lifecycle used for local pursuers.
    pub fn enable_hordes(&mut self) -> Result<()> {
        let below = self.in_wave(1);
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && self.senses_enabled()
                && self.advanced_tactics_enabled()
                && self.zones.parked.is_empty(),
            "hordes require a new campaign"
        );
        let life = self
            .lifecycle
            .as_mut()
            .context("missing monster lifecycle")?;
        ensure!(life.hordes.is_none(), "hordes already enabled");
        let mut hordes = Hordes::new(self.map.catalog(), life.seed)?;
        if below {
            hordes.add_underground(self.map.catalog(), life.seed)?;
        }
        life.hordes = Some(hordes);
        Ok(())
    }
    pub fn from_horde(&self, actor: &Monster<'_>) -> bool {
        self.hordes_enabled() && self.monster_origin(actor).0 == ORIGIN
    }
    pub fn hordes_enabled(&self) -> bool {
        self.lifecycle.as_ref().is_some_and(|s| s.hordes.is_some())
    }
    pub(in crate::world) fn until_horde_tick(&self, moves: u32) -> u32 {
        if !self.hordes_enabled() || !self.senses_enabled() {
            return moves;
        }
        moves.min((PERIOD - self.elapsed_moves % PERIOD) as u32)
    }
    pub(in crate::world) fn advance_hordes(&mut self, start: u64) {
        let ticks = self.elapsed_moves / PERIOD - start / PERIOD;
        if ticks == 0 || self.hp == 0 || !self.hordes_enabled() || !self.senses_enabled() {
            return;
        }
        for _ in 0..ticks {
            let mut life = self.lifecycle.take().expect("enabled");
            let mut hordes = life.hordes.take().expect("enabled");
            hordes.advance(Frontier::new(life.seed));
            if let Some(below) = &mut hordes.underground {
                let tunnels = Tunnels::new(Frontier::new(life.seed), life.zones.keys());
                below.advance(&tunnels, &hordes.roster);
            }
            self.rejoin_hordes(&mut life, &mut hordes);
            life.hordes = Some(hordes);
            self.lifecycle = Some(life);
            self.arrive_hordes();
            if self.hp == 0 {
                break;
            }
        }
    }
}
