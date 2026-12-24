//! Citizens, vehicles and loose objects use normal campaign ids. Queue
//! their delivery until their floor is live, then never regenerate it.
use super::{point, MissionDefinition, Plan};
use crate::{
    overmap::SiteSection,
    world::{
        community::{site_tiles, State},
        World,
    },
    Point,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize)]
struct Vehicle {
    at: Point,
    prototype: String,
    turns: u16,
    fuel: u8,
    wear: u16,
}

#[derive(Clone, Debug, Default, Serialize)]
pub(in crate::world::community) struct Arrival {
    map: String,
    seed: u64,
    pub(super) clear: Vec<Point>,
    pub(super) staff: Vec<(Point, String)>,
    stock: Vec<crate::Spawn>,
    vehicles: Vec<Vehicle>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct Receipt {
    residents: Vec<u32>,
    stock_piles: usize,
}

impl Arrival {
    pub(super) fn new(map: &str) -> Self {
        Self {
            map: map.into(),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(in crate::world::community) fn counts(&self) -> (usize, usize) {
        (self.staff.len(), self.vehicles.len())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.staff.is_empty()
            && self.stock.is_empty()
            && self.vehicles.is_empty()
            && self.clear.is_empty()
    }

    pub(super) fn read(
        &mut self,
        plan: &mut Plan<'_>,
        row: &Value,
        start: Point,
        size: [u16; 2],
    ) -> Result<()> {
        let translate = |p: Point| -> Result<Point> {
            ensure!(
                p.x < size[0] && p.y < size[1],
                "Tacoma occupant outside footprint"
            );
            Ok(Point {
                x: start.x + p.x,
                y: start.y + p.y,
            })
        };
        for mut spawn in plan.data.mission_stock(row, size, plan.rolls)? {
            spawn.position = translate(spawn.position)?;
            ensure!(
                (1..=u32::from(u16::MAX)).contains(&spawn.count),
                "invalid Tacoma quantity"
            );
            self.stock.push(spawn);
        }
        #[derive(Deserialize)]
        struct People {
            #[serde(default)]
            place_npcs: Vec<Value>,
            #[serde(default)]
            place_vehicles: Vec<Value>,
        }
        let people = People::deserialize(row)?;
        for actor in people.place_npcs {
            let name = actor["class"].as_str().context("missing Tacoma resident")?;
            self.staff.push((translate(point(&actor)?)?, name.into()));
            self.seed = plan.rolls.next();
        }
        for vehicle in people.place_vehicles {
            let prototype = vehicle["vehicle"]
                .as_str()
                .context("missing Tacoma vehicle")?;
            let degrees = u16::deserialize(&vehicle["rotation"])?;
            ensure!(
                vehicle["chance"] == 100
                    && degrees % 90 == 0
                    && degrees < 360
                    && plan
                        .data
                        .vehicle_catalog()?
                        .prototypes()
                        .contains_key(prototype),
                "invalid Tacoma vehicle"
            );
            self.vehicles.push(Vehicle {
                at: translate(point(&vehicle)?)?,
                prototype: prototype.into(),
                turns: degrees / 90,
                fuel: plan.rolls.below(51) as u8,
                wear: 40 + plan.rolls.below(61) as u16,
            });
        }
        Ok(())
    }

    fn place(&self, w: &mut World<'_>, receipt: &mut Receipt) -> Result<()> {
        let section = site_tiles::section(&w.map, &self.map).context("missing Tacoma building")?;
        let at = |p| section.translate(p).context("invalid Tacoma square");
        for &local in &self.clear {
            let p = at(local)?;
            w.clear_mission_fields(p);
            w.clear_mission_trap(p);
            // A folded vehicle still owns its fleet id, and a conjured
            // object has a live expiry record. Leave those linked items alone.
            let old: Vec<_> = w
                .instances()
                .filter(|i| {
                    i.position == Some(p)
                        && w.folded_dimensions(i.id).is_none()
                        && w.conjured_seconds(i.id).is_none()
                })
                .collect();
            for item in old {
                for _ in 0..item.count {
                    w.dismiss_item(item.id);
                }
            }
        }
        for spawn in &self.stock {
            // The sawmill puts boards directly on its impassable machinery.
            // Mission deliveries also work while the player occupies a tile.
            let kind = w
                .map
                .catalog()
                .item_kind(&spawn.id)
                .context("missing Tacoma item")?;
            let first = w.insert_items(kind, spawn.count.try_into()?, Some(at(spawn.position)?))?;
            w.apply_spawn_modifiers(first, spawn)?;
            receipt.stock_piles += 1;
        }
        for (p, name) in &self.staff {
            let pos = w.near_free(at(*p)?, 2).context("blocked Tacoma resident")?;
            receipt
                .residents
                .push(w.spawn_npc_seeded(name, pos, self.seed)?);
        }
        if w.vehicles_enabled() {
            self.park(w, &section)?;
        }
        Ok(())
    }

    fn park(&self, w: &mut World<'_>, section: &SiteSection) -> Result<()> {
        use crate::Direction::{East, North, South, West};
        let mut ids = Vec::new();
        for car in &self.vehicles {
            let origin = section
                .translate(car.at)
                .context("invalid Tacoma parking space")?;
            let turns = usize::from((section.turns + car.turns) % 4);
            // Like ordinary mapgen, leave an occupied footprint alone.
            if let Ok(id) = w.spawn_mapgen_vehicle(
                &car.prototype,
                origin,
                [East, South, West, North][turns],
                car.fuel,
                car.wear,
            ) {
                ids.push(id);
            }
        }
        if !ids.is_empty() {
            w.furnish_vehicles(&ids, self.seed)?;
            let locks: Vec<(u32, i64)> = ids.iter().map(|&id| (id, -1)).collect();
            w.lock_vehicles(&locks, self.seed);
        }
        Ok(())
    }
}

impl World<'_> {
    pub(in crate::world::community) fn install_ranch_arrivals(
        &mut self,
        job: &MissionDefinition,
    ) -> Result<()> {
        if job.site.ranch_arrivals.is_empty() {
            return Ok(());
        }
        self.community
            .as_mut()
            .expect("enabled")
            .state
            .ranch_receipts
            .entry(job.id.clone())
            .or_insert(None);
        self.populate_ranch_arrivals(&mut Vec::new())
    }

    pub(in crate::world::community) fn populate_ranch_arrivals(
        &mut self,
        ids: &mut Vec<u32>,
    ) -> Result<()> {
        let state = &self.community.as_ref().context("community disabled")?.state;
        let mut due: Vec<_> = state
            .ranch_receipts
            .iter()
            .filter(|(_, receipt)| receipt.is_none())
            .filter_map(|(key, _)| self.mission_definition(key))
            .filter(|job| job.site.worksites[0].region.zone_id() == self.active_zone())
            .map(|job| {
                (
                    job.site.worksites[0].order,
                    job.id.clone(),
                    job.site.ranch_arrivals.clone(),
                )
            })
            .collect();
        due.sort_by_key(|(order, _, _)| *order);
        for (_, key, changes) in due {
            let mut receipt = Receipt::default();
            for change in changes {
                change.place(self, &mut receipt)?;
            }
            ids.extend(&receipt.residents);
            self.community
                .as_mut()
                .expect("enabled")
                .state
                .ranch_receipts
                .insert(key, Some(receipt));
        }
        Ok(())
    }

    pub(in crate::world::community) fn validate_ranch_arrivals(&self, saved: &State) -> Result<()> {
        let initial = &self.community.as_ref().context("community disabled")?.state;
        let jobs: BTreeSet<_> = saved
            .npcs
            .iter()
            .flat_map(|n| &n.completed)
            .filter(|id| {
                self.mission_definition(id)
                    .is_some_and(|m| !m.site.ranch_arrivals.is_empty())
            })
            .collect();
        ensure!(
            jobs.into_iter().eq(saved.ranch_receipts.keys()),
            "missing or unearned Tacoma delivery"
        );
        let mut assigned = BTreeSet::new();
        for (id, receipt) in &saved.ranch_receipts {
            let job = self.mission_definition(id).context("missing Tacoma job")?;
            let target = job.site.worksites[0].region.zone_id();
            let reported = saved.events.as_ref().and_then(|e| e.first_report(id));
            let Some(receipt) = receipt else {
                ensure!(
                    self.active_zone() != target
                        && !self
                            .zones
                            .parked
                            .get(&target)
                            .is_some_and(|z| reported.is_some_and(|t| z.paused_at > t)),
                    "unclaimed Tacoma delivery"
                );
                continue;
            };
            let map = self
                .zone_map(&target)
                .context("unvisited Tacoma delivery")?;
            let changes = &job.site.ranch_arrivals;
            let mut people = changes.iter().flat_map(|a| &a.staff);
            ensure!(
                saved.populated.contains(&target)
                    && changes
                        .iter()
                        .all(|a| site_tiles::section(map, &a.map).is_some())
                    && self
                        .zones
                        .parked
                        .get(&target)
                        .map_or(true, |z| reported.map_or(true, |t| z.paused_at > t))
                    && receipt.stock_piles == changes.iter().map(|c| c.stock.len()).sum::<usize>(),
                "invalid Tacoma delivery"
            );
            for &resident in &receipt.residents {
                let (_, name) = people.next().context("extra Tacoma resident")?;
                ensure!(
                    resident as usize > initial.npcs.len()
                        && assigned.insert(resident)
                        && saved
                            .npcs
                            .get(resident as usize - 1)
                            .is_some_and(|npc| &npc.template == name),
                    "invalid Tacoma resident"
                );
            }
            ensure!(people.next().is_none(), "missing Tacoma resident");
        }
        Ok(())
    }
}
