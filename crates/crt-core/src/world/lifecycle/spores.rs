//! Fungicide dislodges the surface spores. These are permanent monsters,
//! with the same death and migration history as map spawns. The first dose
//! that works has a record of its own with the source square and directions,
//! never monster stats or loot. Spores that return in play and are dislodged
//! again are ordinary births.
use super::{
    births::{BirthCause, Newborn},
    ensure,
    offspring::Side,
    Context, Monster, Point, Population, Result, World,
};
use crate::{fingerprint::Fingerprint, Direction, SpawnKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(super) const FIRST: usize = super::SlotRange::Spores.start();
const ID: &str = "mon_spore";

/// Every fungicide after the first that worked. Before wave 2 spores only
/// came from an import, so there was never a second one.
pub(super) static AGAIN: BirthCause = BirthCause {
    name: "fungicide",
    wave: 2,
    body_only: false,
    allows: |_, birth| birth.kind == ID && birth.maker.is_none() && birth.side == Side::Wild,
    shape: |_, _| {},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Release {
    pub(super) at: u64,
    center: Point,
    directions: u8,
}

impl Population {
    pub(super) fn spore_birth(&self, slot: usize) -> Option<u64> {
        let release = self.spores?;
        let index = slot.checked_sub(FIRST)?;
        (index < 8 && release.directions & (1 << index) != 0).then_some(release.at)
    }
}

impl<'a> World<'a> {
    /// Only map bounds are immutable. A vehicle or wall may have blocked
    /// a square, and an eligible hit may have converted an existing actor
    /// or failed to spawn a disabled monster. Keep every possible draw
    /// count in a bitset, requiring a successful roll for every birth.
    pub(in crate::world) fn valid_spore_release(
        &self,
        cleared: Option<u64>,
        infected: Option<bool>,
    ) -> bool {
        let source = self.lifecycle.as_ref().and_then(|state| {
            state
                .zones
                .iter()
                .find_map(|(id, z)| z.spores.map(|s| (id, s)))
        });
        let Some((id, release)) = source else {
            return cleared.is_none();
        };
        if cleared != Some(release.at / u64::from(crate::MOVES_PER_TURN)) {
            return false;
        }
        let Some(map) = self.zone_map(id) else {
            return false;
        };
        [false, true].into_iter().any(|patient| {
            if infected.is_some_and(|v| v != patient) {
                return false;
            }
            let (_, Some(hits)) = self.fungicide_rolls(release.at, patient) else {
                return false;
            };
            let mut possible = 1_u16; // Zero draws before the first neighbor.
            for (i, direction) in Direction::ALL.into_iter().enumerate() {
                if release.directions & (1 << i) != 0 {
                    possible = (possible & u16::from(hits)) << 1;
                } else if release
                    .center
                    .neighbor(direction)
                    .is_some_and(|p| map.at(p).is_some())
                {
                    possible |= possible << 1;
                }
            }
            possible != 0
        })
    }

    pub(in crate::world) fn release_spores(&mut self) {
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let zone = self
            .lifecycle
            .as_mut()
            .expect("fungal lifecycle")
            .zones
            .get_mut(id)
            .expect("zone");
        zone.spores = Some(Release {
            at: self.elapsed_moves,
            center: self.player,
            directions: 0,
        });
    }

    fn spore_template(
        &self,
        id: &str,
        at: u64,
        position: Point,
        slot: usize,
    ) -> Result<Monster<'a>> {
        let data = self.map.catalog();
        let def = data.monster_definition(ID).context("missing spore")?;
        ensure!(
            def.hp > 0 && def.attack_cost > 0 && data.spawn_enabled(SpawnKind::Monster, ID),
            "invalid spore definition"
        );
        let mut hash = Fingerprint::new();
        hash.record(&(
            ID,
            self.lifecycle.as_ref().expect("fungal lifecycle").seed,
            id,
            at,
            slot,
        ))?;
        let seed = hash.finish();
        Monster::spawned(slot, position, def, data, seed)
    }

    /// Resolve each candidate against current occupants and terrain. On
    /// reload another actor may have moved onto the original birth square.
    pub(in crate::world) fn spawn_spore(
        &mut self,
        direction: usize,
        position: Point,
    ) -> Result<()> {
        ensure!(self.free_square(position), "occupied spore site");
        let slot = FIRST + direction;
        let mut actor =
            self.spore_template(self.active_zone(), self.elapsed_moves, position, slot)?;
        if self.in_wave(crate::world::gates::COMBAT_FUNGAL_ATTACKS) {
            actor.import_named_attack(
                "PLANT",
                self.elapsed_moves
                    .saturating_add(100 * u64::from(crate::MOVES_PER_TURN)),
            );
        }
        ensure!(
            self.map
                .at(position)
                .is_some_and(|cell| actor.definition.expect("spore").allows_water_depth(cell)),
            "invalid spore habitat"
        );
        let index = self.zombies.partition_point(|m| m.spawn_index < slot);
        ensure!(
            self.zombies
                .get(index)
                .map_or(true, |m| m.spawn_index != slot),
            "duplicate spore"
        );
        #[cfg(feature = "lua")]
        self.lua_actor_event(crate::mods::Event::Monster(ID, false))?;
        let id = self.zones.active.as_deref().unwrap_or("valley");
        let zone = self
            .lifecycle
            .as_mut()
            .expect("fungal lifecycle")
            .zones
            .get_mut(id)
            .expect("zone");
        zone.spores.as_mut().expect("spore release").directions |= 1 << direction;
        self.zombies.insert(index, actor);
        Ok(())
    }

    pub(in crate::world) fn release_again(&mut self, position: Point) -> Result<()> {
        let young = Newborn {
            kind: ID,
            maker: None,
            side: Side::Wild,
            position,
        };
        let slot = self.give_birth(&AGAIN, young)?;
        if self.in_wave(crate::world::gates::COMBAT_FUNGAL_ATTACKS) {
            self.set_attack_wait(slot, "PLANT", self.elapsed_moves, 100);
        }
        Ok(())
    }

    /// Rebuild all births, including dead or absent spores, before routing
    /// migrants and checking each zone's survivors, corpses and kill count.
    pub(in crate::world) fn restore_spores(
        &self,
        maps: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        let Some(lifecycle) = &self.lifecycle else {
            return Ok(0);
        };
        let mut sources = lifecycle
            .zones
            .iter()
            .filter_map(|(id, z)| z.spores.map(|s| (id, z.arrived, s)));
        let Some((id, arrived, release)) = sources.next() else {
            return Ok(0);
        };
        let count = release.directions.count_ones() as usize;
        let zone = maps.get_mut(id.as_str()).context("unknown spore origin")?;
        ensure!(
            lifecycle.fungus.is_some()
                && self.fungal_infections_enabled()
                && sources.next().is_none()
                && (arrived..self.elapsed_moves).contains(&release.at)
                && zone.map.at(release.center).is_some()
                && count <= 6,
            "invalid spore release"
        );
        for (i, direction) in Direction::ALL.into_iter().enumerate() {
            if release.directions & (1 << i) == 0 {
                continue;
            }
            let p = release
                .center
                .neighbor(direction)
                .filter(|&p| zone.map.at(p).is_some())
                .context("spore outside source zone")?;
            let slot = FIRST + i;
            let index = zone.zombies.partition_point(|m| m.spawn_index < slot);
            ensure!(
                zone.zombies
                    .get(index)
                    .map_or(true, |m| m.spawn_index != slot),
                "duplicate spore source"
            );
            zone.zombies
                .insert(index, self.spore_template(id, release.at, p, slot)?);
        }
        Ok(count)
    }
}
