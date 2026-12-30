//! A new character and an imported world share absolute OMT coordinates,
//! map drawing, stair matching, horizontal travel and parked-floor recovery.
#[cfg(test)]
mod central_lab;

use super::{Abs, Atlas, Nearby, Unsaved};
use crate::{
    mapgen::{open_ground, LabRules, MapExtra, Neighbors, Surroundings},
    overmap::{geography::ScenarioMap, ScenarioStart, SiteSection, SECTOR_SIZE},
    Catalog, GeneratedMap, MapLibrary, Point, StartSite, World,
};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeSet, sync::Arc};

pub(super) fn section<'a>(
    data: &'a Catalog,
    maps: &MapLibrary,
    plan: &ScenarioMap,
    at: Abs,
    around: &Neighbors,
) -> Result<(GeneratedMap<'a>, Option<String>)> {
    let id = plan.label(at).context("outside the generated overmap")?;
    let seed = plan.section_seed(at);
    let drawn = maps.scenario_tile(data, id, around, (seed, at[2]), plan.labs);
    let mut tile = match drawn {
        Ok(tile) => tile,
        Err(why) if at == plan.start => {
            return Err(why).with_context(|| format!("drawing starting terrain {id} at {at:?}"))
        }
        Err(_) => return Ok((open_ground(data)?, Some(id.into()))),
    };
    ensure!(
        (tile.map.width(), tile.map.height()) == (SECTOR_SIZE, SECTOR_SIZE),
        "invalid size of {id}"
    );
    if let Some((id, wave)) = plan.extra.as_ref().filter(|_| at == plan.start) {
        let extra = MapExtra {
            id: id.clone(),
            seed: plan.seed,
        };
        if let Some(updated) =
            maps.apply_extra(data, &tile, &extra, Surroundings::default(), *wave)?
        {
            let mut updated = updated;
            updated.map.section = tile.map.section;
            updated.map.section_seed = tile.map.section_seed;
            tile = updated;
        }
    }
    data.geography()?.populate(id, seed, &mut tile)?;
    Ok((tile, None))
}

impl<'a> World<'a> {
    /// Build one starting area at the chosen overmap tile and actual floor.
    /// All 25 sections come from the same atlas, including the central one.
    pub fn new_scenario(
        data: &'a Catalog,
        maps: &MapLibrary,
        start: ScenarioStart<'_>,
    ) -> Result<(Self, StartSite)> {
        Self::new_scenario_with_outfits(data, maps, start, true, false)
    }

    /// Earlier web games issued a loose item for a wearable holder. Choose
    /// that rule before spawning the first resident and keep it on every map.
    pub fn new_scenario_with_outfits(
        data: &'a Catalog,
        maps: &MapLibrary,
        start: ScenarioStart<'_>,
        scenario_outfits: bool,
        single_layers: bool,
    ) -> Result<(Self, StartSite)> {
        let seed = start.seed;
        let mut plan = ScenarioMap::find(data, seed, start.location, start.bordered)?;
        plan.extra = start.map_extra.map(|id| (id.to_owned(), start.wave));
        plan.labs = LabRules::of(start.wave);
        let [x, y, z] = plan.start;
        let area = Nearby::blank([(x - 2) * 24, (y - 2) * 24, z]);
        let mut map = area.map(data, true)?;
        let atlas = Arc::new(Atlas {
            scenario: Some(plan),
            ..Default::default()
        });
        let (spawns, unsupported) = area.draw(&mut map, maps, &atlas, seed)?;
        let central = Point {
            x: 2 * SECTOR_SIZE,
            y: 2 * SECTOR_SIZE,
        };
        let id = map
            .floor_sections
            .iter()
            .find(|p| p.origin == central)
            .context("missing starting section")?
            .map
            .clone();
        let range = 2 * SECTOR_SIZE..3 * SECTOR_SIZE;
        let at = range
            .clone()
            .flat_map(|y| range.clone().map(move |x| Point { x, y }))
            .filter(|&p| map.standing_cost(p).is_some())
            .min_by_key(|p| p.x.abs_diff(60) + p.y.abs_diff(60))
            .with_context(|| format!("no standing square in {id}"))?;
        let mut world = Self::new(map, at)?;
        world.unsaved = Some(Box::new(Unsaved {
            atlas,
            scenario_outfits,
            previews: Default::default(),
            seed,
            areas: Default::default(),
            told: Default::default(),
        }));
        world.zones.active = Some(world.initial_zone_id().into());
        world.enable_wave(start.wave)?;
        world.set_single_layers(single_layers);
        world.set_survivor(start.survivor)?;
        world.seed_combat(seed);
        area.settle(&mut world, &spawns, true)?;
        world.settle_found_start()?;
        world.prepare_start_house(start.location.flags.contains("BOARDED"), seed);
        let position = world
            .choose_start_square(seed, start.location.allows_outside())
            .with_context(|| format!("placing survivor in {id}"))?;
        world.tell_open_ground(unsupported);
        Ok((
            world,
            StartSite {
                map: id,
                position,
                fallback: false,
            },
        ))
    }

    /// Startup searches can extend beyond the initial fifteen-tile view.
    pub(in crate::world) fn cover_scenario_start(&mut self, radius: i32) -> Result<()> {
        let unsaved = self.unsaved.as_mut().context("missing scenario overmap")?;
        let plan = Arc::make_mut(&mut unsaved.atlas)
            .scenario
            .as_mut()
            .context("missing scenario")?;
        plan.cover(self.map.catalog(), plan.start, radius)
    }

    pub(super) fn scenario_map(&self) -> Option<&ScenarioMap> {
        self.unsaved.as_ref()?.atlas.scenario.as_ref()
    }

    /// Draw the same native area as travel would, without settling spawns,
    /// assigning identities, changing the atlas or registering a visit.
    pub(in crate::world) fn scenario_preview(
        &self,
        maps: &MapLibrary,
        origin: Abs,
    ) -> Option<Arc<crate::world::senses::EdgeArea>> {
        let source = self.unsaved.as_ref()?;
        source.atlas.scenario.as_ref()?;
        source
            .previews
            .area(origin, self.optics(), self.elevation(), || {
                let area = Nearby::blank(origin);
                let mut map = area.map(self.map.catalog(), true).ok()?;
                area.draw(&mut map, maps, &source.atlas, source.seed).ok()?;
                Some(map)
            })
    }

    /// Origin key used throughout travel, snapshots and lifecycle accounting.
    pub fn initial_zone_id(&self) -> &'static str {
        if self.scenario_map().is_some() {
            "bn/start"
        } else {
            "valley"
        }
    }

    /// Whether scenario residents wear their declared equipment holders.
    pub fn scenario_outfits(&self) -> bool {
        self.unsaved.as_ref().is_some_and(|u| u.scenario_outfits)
    }

    /// Absolute overmap terrain coordinates of the original starting tile.
    pub fn scenario_origin(&self) -> Option<Abs> {
        Some(self.scenario_map()?.start)
    }

    pub fn scenario_fingerprint(&self) -> Option<u64> {
        Some(self.scenario_map()?.fingerprint)
    }

    /// The map extra that the scenario put on the first tile, and that tile.
    pub fn scenario_extra(&self) -> Option<(&str, Abs)> {
        let map = self.scenario_map()?;
        Some((map.extra.as_ref()?.0.as_str(), map.start))
    }

    pub fn scenario_seed(&self) -> Option<u64> {
        Some(self.scenario_map()?.seed)
    }

    /// Look up a generated tile without generating anything for a view.
    pub fn scenario_terrain(&self, at: Abs) -> Option<&str> {
        self.scenario_map()?.label(at)
    }

    /// The middle and the name of every city on the overmaps that exist. BN
    /// takes the name from the list of the language, so there are two of them:
    /// the English and the Korean one.
    pub fn scenario_cities(&self) -> impl Iterator<Item = ([i32; 2], [&'static str; 2])> + '_ {
        let cities = self.scenario_map().into_iter().flat_map(|map| map.cities());
        cities.map(|(at, roll)| (at, crate::mapgen::annotations::town_names(roll)))
    }

    /// The buildings at the surface of the overmaps close to a tile.
    pub(in crate::world) fn scenario_landmarks(
        &self,
        near: [i32; 2],
        radius: i32,
    ) -> impl Iterator<Item = ([i32; 2], &str)> + '_ {
        let map = self.scenario_map().into_iter();
        map.flat_map(move |map| map.landmarks(near, radius))
    }

    /// Keep the OMT rotations for NPCs, vehicles and mission objectives.
    pub fn scenario_sections(&self) -> Option<Arc<[SiteSection]>> {
        self.scenario_map().map(|_| self.map.floor_sections.clone())
    }
}

/// Check only the saved addresses here. The rebuilt maps validate the
/// matching staircases and passable borders before admitting the survivor.
pub(super) fn connected_areas(start: Abs, areas: &[Abs]) -> bool {
    let mut unseen = areas.iter().copied().collect::<BTreeSet<_>>();
    let mut pending = vec![start];
    while let Some(area) = pending.pop() {
        let sides = (0..6).map(|side| super::adjacent(area, side));
        let corners = super::super::travel::corners(area).map(|(to, _, _)| to);
        for next in sides.chain(corners) {
            if unseen.remove(&next) {
                pending.push(next);
            }
        }
    }
    unseen.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saved coordinates sort by address. A staircase can precede the
    /// horizontal area it connects to, but that area must still exist.
    #[test]
    fn scenario_areas_need_a_path_to_the_start() {
        let home = [-1488, 192, 0];
        let west = super::super::adjacent(home, 2);
        let lower = super::super::adjacent(west, 0);
        assert!(connected_areas(home, &[lower, west]));
        assert!(!connected_areas(home, &[lower]));
        assert!(!connected_areas(home, &[[i32::MAX, i32::MIN, 1]]));
    }
}
