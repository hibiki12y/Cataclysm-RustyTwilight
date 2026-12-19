//! The cabin has a separate population pass for a horse, wagon and supplies.
//! The save already owns the moved items and vehicle. Only the original
//! horse has to be reconstructed before validating migrations and deaths.
use super::super::{State, World};
use super::{CABIN, CHRIS};
use crate::{overmap::RegionCoord, Direction, Monster, Point, Spawn, SpawnKind};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize)]
pub(in crate::world::community) struct Cabin {
    goods: Vec<Spawn>,
    horse: Point,
}

impl Cabin {
    pub(super) fn read(spawns: Vec<Spawn>) -> Result<Self> {
        let mut goods = Vec::new();
        let mut horse = None;
        for spawn in spawns {
            match spawn.kind {
                SpawnKind::Item => goods.push(spawn),
                SpawnKind::Monster => {
                    ensure!(
                        spawn.id == "mon_horse" && spawn.count == 1 && horse.is_none(),
                        "unexpected cabin occupant"
                    );
                    horse = Some(spawn.position);
                }
            }
        }
        Ok(Self {
            goods,
            horse: horse.context("missing cabin horse")?,
        })
    }
}

impl World<'_> {
    fn earned_cabin(&self, state: &State) -> Option<&Cabin> {
        let job = self.mission_definition(CHRIS)?;
        let cabin = job.site.cabin.as_ref()?;
        state
            .npcs
            .iter()
            .any(|n| n.completed.contains(CHRIS))
            .then_some(cabin)
    }

    pub(in crate::world::community) fn needs_cabin_stock(&self, state: &State) -> bool {
        !state.cabin_stocked
            && self.map.section.as_ref().is_some_and(|s| s.map == CABIN)
            && self.active_zone() == RegionCoord::new(2, 0).zone_id()
            && self.earned_cabin(state).is_some()
    }

    pub(in crate::world::community) fn stock_cabin(&mut self) -> Result<()> {
        if !self.needs_cabin_stock(&self.community.as_ref().expect("community").state) {
            return Ok(());
        }
        let stock = self
            .earned_cabin(&self.community.as_ref().expect("community").state)
            .expect("earned cabin")
            .clone();
        let section = self.map.section.clone().expect("cabins are standalone");
        for mut spawn in stock.goods {
            spawn.position = section
                .translate(spawn.position)
                .context("invalid cabin supplies")?;
            self.place_spawn(&spawn)?;
        }
        let at = section
            .translate(stock.horse)
            .context("invalid cabin horse")?;
        let at = self.near_free(at, 2).context("no room for cabin horse")?;
        self.add_cabin_horse(at)?;
        if self.vehicles_enabled() {
            let at = section
                .translate(Point { x: 5, y: 3 })
                .context("invalid cabin wagon")?;
            let facing = [
                Direction::West,
                Direction::North,
                Direction::East,
                Direction::South,
            ][usize::from(section.turns % 4)];
            self.spawn_vehicle("uncovered_wagon", at, facing, 0)?;
        }
        self.community
            .as_mut()
            .expect("community")
            .state
            .cabin_stocked = true;
        Ok(())
    }

    fn add_cabin_horse(&mut self, at: Point) -> Result<()> {
        let data = self.map.catalog();
        let seed = self.map.section_seed.context("missing cabin seed")?;
        let def = data
            .monster_definition("mon_horse")
            .context("missing cabin horse")?;
        // This ordinary mapgen spawn is the empty cabin's first native
        // actor. Traveling visitors retain their own, higher slot numbers.
        ensure!(
            self.zombies.first().map_or(true, |m| m.spawn_index != 0),
            "occupied cabin spawn slot"
        );
        let mut horse = Monster::revived(0, at, def);
        horse.hp = def.hp;
        horse.loot = data.monster_loot("mon_horse", seed)?;
        horse.held = data.held_loot(def, seed)?;
        self.zombies.insert(0, horse);
        Ok(())
    }

    pub(in crate::world) fn restore_cabin_population(
        &self,
        saved: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<usize> {
        let Some(state) = saved.filter(|s| s.cabin_stocked) else {
            return Ok(0);
        };
        let cabin = self
            .earned_cabin(state)
            .context("unearned cabin supplies")?;
        let zone = RegionCoord::new(2, 0).zone_id();
        ensure!(state.populated.contains(&zone), "unvisited cabin");
        let floor = zones.get_mut(zone.as_str()).context("missing cabin")?;
        let section = floor
            .map
            .section
            .as_ref()
            .filter(|s| s.map == CABIN)
            .context("wrong cabin map")?;
        let at = section
            .translate(cabin.horse)
            .context("invalid cabin horse")?;
        floor.add_cabin_horse(at)?;
        Ok(1)
    }
}
