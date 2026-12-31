//! The floor over or under any visited floor, for whoever needs one that
//! nobody has walked to: an aircraft on its way up, or the upper deck of a
//! vehicle. BN keeps all 21 levels of every place, and most of them are open
//! air with the roofs of the squares below.
//!
//! A map that describes such a floor is drawn as on a visit. Everywhere else
//! the floor is a bare one, as construction makes it (`bare`). Once nobody
//! needs an untouched bare floor any more, [`World::sweep_air`] forgets it,
//! and the next flight makes the same one again. So a long flight leaves
//! neither maps nor records behind.

use anyhow::{bail, ensure, Context, Result};

use super::super::{Site, Tile};
use super::World;
use crate::overmap::{Frontier, LevelCoord, Vertical};
use crate::{world::gates, Cell, Map, MapLibrary, Point, WorldSnapshot};

/// Where the map of a floor comes from that does not exist yet.
#[derive(Clone, Copy)]
pub(in crate::world) enum FloorSource<'m> {
    /// Only open air, roofs and rock.
    Bare,
    /// The start maps, for the overmap of a BN world.
    Maps(&'m MapLibrary),
    /// The regions of the old campaign.
    Campaign(&'m Frontier, &'m MapLibrary),
}

fn step(dir: Vertical) -> i8 {
    match dir {
        Vertical::Up => 1,
        Vertical::Down => -1,
    }
}

impl<'a> World<'a> {
    /// The id of the floor in `dir` of a visited one, whether it exists yet
    /// or not. `None` past the highest and the lowest floor.
    pub(in crate::world) fn floor_id(&self, zone: &str, dir: Vertical) -> Option<String> {
        if self.zone_map(zone)?.native.is_some() {
            return self.native_floor_id(zone, dir);
        }
        Some(LevelCoord::from_zone_id(zone)?.neighbor(dir)?.zone_id())
    }

    /// The floor in `dir` of a visited one. It is made if it does not exist,
    /// without a visit: no time passes and nobody moves. After an error
    /// nothing has changed.
    pub(in crate::world) fn ensure_floor(
        &mut self,
        zone: &str,
        dir: Vertical,
        source: FloorSource<'_>,
    ) -> Result<String> {
        ensure!(self.in_wave(gates::V_FLIGHT), "no floors in the open air");
        let id = self
            .floor_id(zone, dir)
            .context("no floor beyond the height limit")?;
        if self.zone_map(&id).is_some() {
            return Ok(id);
        }
        ensure!(self.settlement.is_some(), "no settlement");
        ensure!(
            self.visited_zones().count() < WorldSnapshot::MAX_ZONES,
            "visited region limit reached"
        );
        let mut next = self.clone();
        next.make_floor(zone, dir, &id, source)?;
        *self = next;
        Ok(id)
    }

    fn make_floor(
        &mut self,
        zone: &str,
        dir: Vertical,
        id: &str,
        source: FloorSource<'_>,
    ) -> Result<()> {
        let map = self.zone_map(zone).context("unknown floor")?;
        let z = map.elevation() + step(dir);
        if map.native.is_some() {
            if let FloorSource::Maps(maps) = source {
                let drawn = self.described_floor(zone, dir) != Some(false) || z <= 0;
                if drawn && self.draw_floor_beside(maps, zone, dir)?.is_some() {
                    self.register_drawn(id);
                    return if z > 0 {
                        self.cover_air(zone, id)
                    } else {
                        Ok(())
                    };
                }
            }
            ensure!(z != 0, "the ground there was left out of the import");
        } else {
            ensure!(map.floor_sections.is_empty(), "visit the next floor first");
            let described = (0..map.height())
                .flat_map(|y| (0..map.width()).map(move |x| Point { x, y }))
                .any(|p| map.at(p).is_some_and(|c| dir.available(c)));
            if described || z == 0 {
                return self.make_campaign_floor(id, source);
            }
        }
        self.add_bare_floor(zone, dir, id, self.player)
    }

    /// A floor of the old campaign that a stair or its road network describes.
    fn make_campaign_floor(&mut self, id: &str, source: FloorSource<'_>) -> Result<()> {
        let FloorSource::Campaign(plan, maps) = source else {
            bail!("visit the next floor first");
        };
        let at = LevelCoord::from_zone_id(id).context("invalid floor")?;
        ensure!(at.z != 0, "visit the ground first");
        let fresh = plan.generate_level(self.map.catalog(), maps, at)?.world;
        // Go there and back at no cost, so that it is set up as on a visit.
        let mut away = self.clone();
        let home = self.active_zone().to_owned();
        away.enter_zone(id, Some(fresh))?;
        away.enter_zone(&home, None)?;
        *self = away;
        Ok(())
    }

    /// Whether the survivor can have flown over a square without a floor.
    pub(in crate::world) fn may_hover(&self, map: &Map<'_>, p: Point) -> bool {
        self.in_wave(gates::V_FLIGHT)
            && map.elevation() > 0
            && map.resident(p).is_some_and(|c| !map.supported(c))
    }

    /// Nobody stands in the open air of a loaded save, only a vehicle holds
    /// somebody up there.
    pub(in crate::world) fn check_footing(&self) -> Result<()> {
        ensure!(
            !self.may_hover(&self.map, self.player) || self.vehicle_at(self.player).is_some(),
            "nothing holds the survivor in the air"
        );
        for n in self.npcs().filter(|n| n.alive()) {
            let hangs = self
                .zone_map(&n.zone)
                .is_some_and(|map| self.may_hover(map, n.position));
            ensure!(
                !hangs || self.vehicle_in_zone(&n.zone, n.position).is_some(),
                "nothing holds a resident in the air"
            );
        }
        Ok(())
    }

    /// What a floor keeps from its first visit on.
    pub(in crate::world) fn register_drawn(&mut self, id: &str) {
        let now = self.elapsed_moves;
        let known = self
            .settlement
            .as_ref()
            .is_some_and(|s| s.zones.contains_key(id));
        self.with_parked_area(id, |world| {
            if !known {
                world.enter_settlement(now);
            }
            let map = world.map.clone();
            world.register_bare_traps(id, &map);
            world.register_bare_environment(id, &map);
        });
        self.register_bare_lifecycle(id);
        self.register_bare_senses(id);
        self.register_bare_community(id);
        self.register_bare_vehicles(id);
    }

    /// Put the roofs of the floor `zone` where a drawn floor over it has only
    /// air (BN `map::add_roofs`).
    fn cover_air(&mut self, zone: &str, id: &str) -> Result<()> {
        let upper = self.zone_map(id).context("drawn floor")?;
        let roofs: Vec<_> = (0..upper.height())
            .flat_map(|y| (0..upper.width()).map(move |x| Point { x, y }))
            .filter(|&p| {
                upper
                    .at(p)
                    .is_some_and(|c| c.terrain.id == "t_open_air" && c.furniture.is_none())
            })
            .filter_map(|p| Some((p, self.roof_of(zone, p)?)))
            .collect();
        for (p, roof) in roofs {
            self.edit_floor(id, p, roof)?;
        }
        Ok(())
    }

    /// What stands on a square of the floor in `dir`, without making it.
    /// `None` outside the map, and where only the generator knows it.
    pub(in crate::world) fn floor_square(
        &self,
        zone: &str,
        dir: Vertical,
        p: Point,
    ) -> Option<Cell<'a>> {
        let id = self.floor_id(zone, dir)?;
        if let Some(map) = self.zone_map(&id) {
            return map.resident(p);
        }
        let map = self.zone_map(zone)?;
        map.at(p)?;
        let z = map.elevation() + step(dir);
        if z <= 0
            || !map.floor_sections.is_empty() && map.native.is_none()
            || self.described_floor(zone, dir) == Some(true)
        {
            return None;
        }
        self.roof_of(zone, p).or_else(|| {
            Some(Cell {
                terrain: self.map.catalog().terrain("t_open_air")?,
                furniture: None,
            })
        })
    }

    /// Forget each bare floor in the open air where nothing differs from the
    /// roofs below it, unless the survivor is there or on a floor above it.
    pub(in crate::world) fn sweep_air(&mut self) {
        if !self.in_wave(gates::V_FLIGHT) {
            return;
        }
        let mut air: Vec<_> = self
            .zones
            .parked
            .iter()
            .filter(|(id, zone)| zone.map.elevation() > 0 && self.is_bare_floor(id))
            .map(|(id, zone)| (std::cmp::Reverse(zone.map.elevation()), id.clone()))
            .collect();
        // From the top down: a floor stays while there is one above it.
        air.sort_unstable();
        for (_, id) in air {
            let above = self.floor_id(&id, Vertical::Up);
            if above.map_or(true, |up| self.zone_map(&up).is_none()) && self.untouched_air(&id) {
                self.forget_floor(&id);
            }
        }
    }

    fn untouched_air(&self, id: &str) -> bool {
        let Some(zone) = self.zones.parked.get(id) else {
            return false;
        };
        let empty = zone.ground.is_empty()
            && zone.monsters.is_empty()
            && !self.vehicles().any(|v| v.zone == id)
            && !self.npcs().any(|n| n.zone == id)
            && self.lifecycle_untouched(id)
            && self.traps_untouched(id)
            && self.environment_untouched(id);
        empty && self.site_untouched(id) && !self.zone_named(id)
    }

    /// Whether the record of a bare floor holds nothing but the roofs below.
    fn site_untouched(&self, id: &str) -> bool {
        let Some(below) = self.floor_id(id, Vertical::Down) else {
            return false;
        };
        let sites = self.settlement.as_ref().map(|s| &s.zones);
        let (Some(map), Some(site)) = (self.zone_map(id), sites.and_then(|s| s.get(id))) else {
            return false;
        };
        let roofs = (0..map.height()).all(|y| {
            (0..map.width()).all(|x| {
                let p = Point { x, y };
                map.at(p).is_some_and(|c| {
                    let roof = self.roof_of(&below, p);
                    let id = roof.map_or("t_open_air", |c| c.terrain.id.as_str());
                    c.furniture.is_none() && c.terrain.id == id
                })
            })
        });
        let rest = Site {
            changes: Default::default(),
            ..site.clone()
        };
        let mut fresh = Site::scan(map);
        fresh.bare = site.bare;
        // An imported grid gives every floor a list of batteries.
        fresh.banks = site.banks.as_ref().map(|_| Default::default());
        roofs
            && site
                .changes
                .values()
                .all(|e| e.original == Tile::from_air())
            && serde_json::to_value(rest).ok() == serde_json::to_value(fresh).ok()
    }

    /// Whether a record outside the floor itself names it, such as a trap
    /// line, a job or a zone for loot.
    fn zone_named(&self, id: &str) -> bool {
        let quoted = format!("\"{id}\"");
        let holds = |json: serde_json::Result<String>| json.map_or(true, |s| s.contains(&quoted));
        self.passage_from(id)
            || holds(serde_json::to_string(&self.features))
            || holds(serde_json::to_string(&self.loot_zones))
    }

    fn forget_floor(&mut self, id: &str) {
        self.zones.parked.remove(id);
        if let Some(s) = &mut self.settlement {
            s.zones.remove(id);
        }
        self.forget_lifecycle(id);
        self.forget_traps(id);
        self.forget_senses(id);
        self.forget_environment(id);
        self.forget_community(id);
        self.forget_vehicle_zone(id);
    }
}

impl Tile {
    fn from_air() -> Self {
        Self {
            terrain: "t_open_air".into(),
            furniture: None,
        }
    }
}

#[cfg(test)]
pub(in crate::world) mod tests;
