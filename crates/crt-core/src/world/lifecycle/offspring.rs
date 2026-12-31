//! Permanent creatures born when another dies. Rebuild their initial
//! attributes and loot before routing visitors, then check each parent
//! against its final form in the zone where it died.
use super::{Monster, Population, World};
use crate::{
    catalog::DeathSpawn, fingerprint::Fingerprint, random::Random, Direction, Item, Point,
    SpawnKind,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// One group reserves nine slots, one for the source tile and one for each
// possible neighbor.
pub(super) const FIRST: usize = super::SlotRange::Offspring.start();
const SITES: usize = 9;
const LIMIT: usize = (crate::world::community::events::PET_SLOT - FIRST) / SITES;
const SCRAP: &str = "slime_scrap";
const CHILDREN: [&str; 5] = [
    "mon_halfworm",
    "mon_sewer_rat",
    "mon_giant_cockroach_nymph",
    "mon_blob",
    "mon_blob_small",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(in crate::world) enum Side {
    Wild,
    Friendly,
    Truce(u64),
}

/// These values identify the parent, never the resulting child's stats.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Brood {
    Worms,
    Rats,
    Nymphs,
    Split { speed: u16, side: Side },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
enum BlobMorph {
    #[serde(rename = "mon_blob_small")]
    Small,
    #[serde(rename = "mon_blob")]
    Regular,
    #[serde(rename = "mon_blob_large")]
    Large,
}

impl BlobMorph {
    fn from_id(id: &str) -> Option<Self> {
        match id {
            "mon_blob_small" => Some(Self::Small),
            "mon_blob" => Some(Self::Regular),
            "mon_blob_large" => Some(Self::Large),
            _ => None,
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Small => "mon_blob_small",
            Self::Regular => "mon_blob",
            Self::Large => "mon_blob_large",
        }
    }
}

/// Swarm morph or speed change recorded on a dead blob parent whose living
/// `SwarmState` is no longer present in the snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SwarmParent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    morph: Option<BlobMorph>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    speed: Option<u16>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Birth {
    pub(super) at: u64,
    parent: usize,
    center: Point,
    brood: Brood,
    sites: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    swarm: Option<SwarmParent>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(in crate::world) struct Offspring {
    pub(super) side: Side,
    /// The first instant from which this creature can earn moves.
    pub(in crate::world) born_at: u64,
    pub(super) source: u64,
    /// The young of a pet: friendly with the permanent `pet` effect. The
    /// cause of the birth sets it, so a load finds it again.
    #[serde(skip)]
    pub(in crate::world) pet: bool,
}

impl Offspring {
    pub(in crate::world) fn friendly(self) -> bool {
        self.side == Side::Friendly
    }

    pub(in crate::world) fn pet(self) -> bool {
        self.pet
    }

    pub(in crate::world) fn truce(self) -> Option<u64> {
        match self.side {
            Side::Truce(until) => Some(until),
            _ => None,
        }
    }
}

struct Young {
    id: &'static str,
    count: usize,
    mass: Option<u16>,
    side: Side,
}

impl Brood {
    fn of(parent: &Monster<'_>, at: u64) -> Option<Self> {
        Some(match parent.definition?.death_spawn()? {
            DeathSpawn::Worms => Self::Worms,
            DeathSpawn::Rats => Self::Rats,
            DeathSpawn::Nymphs => Self::Nymphs,
            DeathSpawn::Blobs => {
                let side = if parent.bn_friendly() {
                    Side::Friendly
                } else if let Some(until) = parent.timers.friendly_until.filter(|&t| t > at) {
                    Side::Truce(until)
                } else {
                    Side::Wild
                };
                Self::Split {
                    speed: parent.stats.speed,
                    side,
                }
            }
        })
    }

    fn roll(self, rolls: &mut Random) -> Young {
        let (id, count) = match self {
            Self::Worms => ("mon_halfworm", 2),
            Self::Rats => ("mon_sewer_rat", 7),
            Self::Nymphs => ("mon_giant_cockroach_nymph", 1 + rolls.below(3) as usize),
            Self::Split { speed, side } => {
                let mass = speed.saturating_sub(30 + rolls.below(21) as u16);
                return Young {
                    id: if mass < 50 {
                        "mon_blob_small"
                    } else {
                        "mon_blob"
                    },
                    count: if mass == 0 { 0 } else { 2 },
                    mass: Some(mass),
                    side,
                };
            }
        };
        Young {
            id,
            count,
            mass: None,
            side: Side::Wild,
        }
    }
}

impl Birth {
    fn rolls(self, zone: &str, seed: u64) -> Result<Random> {
        let mut hash = Fingerprint::new();
        hash.record(&("offspring", seed, zone, self.parent, self.at))?;
        Ok(Random(hash.finish()))
    }

    fn site(self, i: usize) -> Option<Point> {
        if i == 0 {
            Some(self.center)
        } else {
            self.center.neighbor(Direction::ALL[i - 1])
        }
    }

    /// Moving walls and occupants cannot be reconstructed from a later
    /// snapshot. The recorded sites must still be distinct and in bounds.
    fn children<'a>(
        self,
        world: &World<'a>,
        zone: &str,
        seed: u64,
        index: usize,
    ) -> Result<Vec<Monster<'a>>> {
        let data = world.map.catalog();
        let young = self.brood.roll(&mut self.rolls(zone, seed)?);
        let count = self.sites.count_ones() as usize;
        ensure!(
            index < LIMIT
                && self.sites < 1 << SITES
                && count > 0
                && count <= young.count
                && world.map.at(self.center).is_some()
                && data.spawn_enabled(SpawnKind::Monster, young.id),
            "invalid offspring sites"
        );
        let def = data
            .monster_definition(young.id)
            .context("missing offspring definition")?;
        ensure!(
            def.hp > 0 && def.attack_cost > 0,
            "invalid offspring definition"
        );
        let mut actors = Vec::with_capacity(count);
        for i in 0..SITES {
            if self.sites & (1 << i) == 0 {
                continue;
            }
            let p = self
                .site(i)
                .filter(|&p| world.map.at(p).is_some())
                .context("offspring outside map")?;
            let slot = FIRST + index * SITES + i;
            let mut hash = Fingerprint::new();
            hash.record(&(seed, zone, slot, self))?;
            let source = hash.finish();
            let origin = Offspring {
                side: young.side,
                born_at: self.at,
                source,
                pet: false,
            };
            let mut child = Monster::spawned(slot, p, def, data, source)?;
            if let Some(mass) = young.mass {
                child.stats.speed = mass;
                child.stats.hp = mass;
            }
            child.hp = child.stats.hp;
            child.offspring = Some(origin);
            child.timers.friendly_until = origin.truce();
            actors.push(child);
        }
        Ok(actors)
    }
}

impl Population {
    pub(super) fn offspring_birth(&self, slot: usize) -> Option<u64> {
        let n = slot.checked_sub(FIRST)?;
        let b = self.broods.get(n / SITES)?;
        (b.sites & (1 << (n % SITES)) != 0).then_some(b.at)
    }

    /// Whether a brood on record came out of the body in this slot.
    pub(super) fn is_parent(&self, slot: usize) -> bool {
        self.broods.iter().any(|birth| birth.parent == slot)
    }

    pub(super) fn validate_parents(
        &self,
        world: &World<'_>,
        now: u64,
        swarm_enabled: bool,
    ) -> Result<()> {
        let mut parents = BTreeSet::new();
        for (i, birth) in self.broods.iter().enumerate() {
            let slot = birth.parent;
            let row = world
                .zombies
                .binary_search_by_key(&slot, |m| m.spawn_index)
                .map_err(|_| anyhow::anyhow!("missing offspring parent"))?;
            let parent = &world.zombies[row];
            let born = self
                .visitors
                .get(&slot)
                .map_or_else(|| self.born(slot), |v| v.born);
            let brood = if let Some(change) = birth.swarm {
                ensure!(
                    swarm_enabled && (change.morph.is_some() || change.speed.is_some()),
                    "invalid offspring parent"
                );
                let mut transformed = parent.clone();
                if let Some(morph) = change.morph {
                    let parent_def = parent.definition.context("invalid offspring parent")?;
                    ensure!(
                        crate::world::tactics::swarm::can_morph_to_blob(parent_def),
                        "invalid offspring parent"
                    );
                    let def = world
                        .map
                        .catalog()
                        .monster_definition(morph.id())
                        .context("invalid offspring parent")?;
                    transformed.transform(def);
                }
                if let Some(speed) = change.speed {
                    ensure!(
                        speed > 0
                            && transformed
                                .definition
                                .is_some_and(|d| d.species.contains("BLOB")),
                        "invalid offspring parent"
                    );
                    transformed.stats.speed = speed;
                }
                Brood::of(&transformed, birth.at)
            } else {
                Brood::of(parent, birth.at)
            };
            ensure!(
                parents.insert(slot)
                    && (born..=now).contains(&birth.at)
                    && (!(FIRST..crate::world::community::events::PET_SLOT).contains(&slot)
                        || slot < FIRST + i * SITES)
                    && self.changed.get(&slot).is_some_and(|f| f.dead
                        && !f.deactivated
                        && f.remains
                            .as_ref()
                            .map_or(true, |body| body.position == birth.center
                                && body.died_at == birth.at))
                    && brood == Some(birth.brood),
                "invalid offspring parent"
            );
        }
        Ok(())
    }
}

#[derive(Default)]
pub(in crate::world) struct Pending<'a> {
    pub(in crate::world) scrap: Option<(Item, u16)>,
    group: Option<(Birth, Vec<Monster<'a>>)>,
    brainblob: bool,
}

impl<'a> World<'a> {
    pub(in crate::world) fn death_spawns_enabled(&self) -> bool {
        self.lifecycle
            .as_ref()
            .is_some_and(|life| life.offspring_rules.is_some())
    }

    /// Older campaigns keep the original corpse and no descendants.
    pub fn enable_death_spawns(&mut self) -> Result<()> {
        let life = self.lifecycle.as_mut().context("missing lifecycle")?;
        ensure!(
            self.elapsed_moves == 0
                && self.hp > 0
                && life.death_rules.is_some()
                && life.offspring_rules.is_none(),
            "death spawns require a new world with death effects"
        );
        let data = self.map.catalog();
        let mut hash = Fingerprint::new();
        for id in CHILDREN {
            hash.record(&(
                id,
                data.spawn_enabled(SpawnKind::Monster, id),
                data.monster_definition(id),
            ))?;
        }
        hash.record(&(
            data.spawn_enabled(SpawnKind::Item, SCRAP),
            data.item_definition(SCRAP)
                .map(|d| (d.count_by_charges, d.default_charges)),
        ))?;
        life.offspring_rules = Some(hash.finish());
        Ok(())
    }

    /// The dying parent still occupies the center until all drops succeed.
    pub(in crate::world) fn prepare_offspring(&self, actor: &Monster<'_>) -> Result<Pending<'a>> {
        let mut pending = Pending {
            brainblob: actor.definition.is_some_and(|d| d.is_brainblob_death()),
            ..Pending::default()
        };
        let Some(life) = self
            .lifecycle
            .as_ref()
            .filter(|s| s.offspring_rules.is_some())
        else {
            return Ok(pending);
        };
        let Some(brood) = Brood::of(actor, self.elapsed_moves) else {
            return Ok(pending);
        };
        let swarm = matches!(brood, Brood::Split { .. })
            .then(|| actor.timers.state.swarm.as_deref())
            .flatten()
            .and_then(|s| {
                let morph = s.morph.as_deref().and_then(BlobMorph::from_id);
                let speed = s.speed;
                (morph.is_some() || speed.is_some()).then_some(SwarmParent { morph, speed })
            });
        let id = self.active_zone();
        let mut birth = Birth {
            at: self.elapsed_moves,
            parent: actor.spawn_index,
            center: actor.position,
            brood,
            sites: 0,
            swarm,
        };
        let mut rolls = birth.rolls(id, life.seed)?;
        let young = brood.roll(&mut rolls);
        let data = self.map.catalog();
        if young.mass.is_some() && data.spawn_enabled(SpawnKind::Item, SCRAP) {
            pending.scrap = data
                .item_kind(SCRAP)
                .map(|item| (item, if young.count == 0 { 3 } else { 1 }));
        }
        let Some(def) = data
            .monster_definition(young.id)
            .filter(|_| young.count > 0 && data.spawn_enabled(SpawnKind::Monster, young.id))
        else {
            return Ok(pending);
        };
        let mut candidates = Vec::new();
        for i in 0..SITES {
            let Some(p) = birth.site(i) else { continue };
            let vacant = if i == 0 {
                p != self.player
                    && self.vehicle_at(p).is_none()
                    && self.npc_at(p).is_none()
                    && self.map.standing_cost(p).is_some()
            } else {
                self.free_square(p)
            };
            if vacant && self.map.at(p).is_some_and(|c| def.allows_water_depth(c)) {
                candidates.push((if i == 0 { 0 } else { rolls.next() }, i));
            }
        }
        candidates.sort_unstable();
        for (_, i) in candidates.into_iter().take(young.count) {
            birth.sites |= 1 << i;
        }
        if birth.sites != 0 {
            let index = life.zones[id].broods.len();
            let actors = birth.children(self, id, life.seed, index)?;
            pending.group = Some((birth, actors));
        }
        Ok(pending)
    }

    pub(in crate::world) fn place_offspring(&mut self, pending: Pending<'a>) {
        if pending.brainblob && self.in_wave(crate::gates::COMBAT_SWARM_ATTACKS) {
            self.release_brainblob_minions();
        }
        let Some((birth, actors)) = pending.group else {
            return;
        };
        let zone = self.zones.active.as_deref().unwrap_or("valley");
        std::sync::Arc::make_mut(
            self.lifecycle
                .as_mut()
                .expect("lifecycle")
                .zones
                .get_mut(zone)
                .expect("source zone"),
        )
        .broods
        .push(birth);
        for actor in actors {
            let at = self
                .zombies
                .partition_point(|m| m.spawn_index < actor.spawn_index);
            #[cfg(feature = "lua")]
            if let Some(session) = self.lua_session.as_mut() {
                session.notify_committed(crate::mods::Event::Monster(actor.kind.id(), false));
            }
            self.zombies.insert(at, actor);
        }
    }

    pub(in crate::world) fn restore_offspring(
        &self,
        maps: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        let Some(life) = &self.lifecycle else {
            return Ok(0);
        };
        let mut count = 0;
        for (id, population) in &life.zones {
            if population.broods.is_empty() {
                continue;
            }
            ensure!(life.offspring_rules.is_some(), "unexpected offspring");
            let zone = maps
                .get_mut(id.as_str())
                .context("missing offspring zone")?;
            let mut earliest = population.arrived;
            for (i, birth) in population.broods.iter().enumerate() {
                ensure!(
                    (earliest..=self.elapsed_moves).contains(&birth.at),
                    "invalid offspring date"
                );
                earliest = birth.at;
                for child in birth.children(zone, id, life.seed, i)? {
                    let at = zone
                        .zombies
                        .binary_search_by_key(&child.spawn_index, |m| m.spawn_index)
                        .err()
                        .context("duplicate offspring slot")?;
                    zone.zombies.insert(at, child);
                    count += 1;
                }
            }
        }
        Ok(count)
    }
}
