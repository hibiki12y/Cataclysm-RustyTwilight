//! A new character and an imported world share absolute OMT coordinates,
//! map drawing, stair matching, horizontal travel and parked-floor recovery.
#[cfg(test)]
mod central_lab;

use super::{Abs, Atlas, Nearby, Unsaved};
use crate::{
    gates,
    mapgen::{open_ground, LabRules, MapExtra, Neighbors, Surroundings},
    overmap::{geography::ScenarioMap, PracticeGround, ScenarioStart, SiteSection, SECTOR_SIZE},
    Catalog, GeneratedMap, MapLibrary, Point, SpawnKind, StartSite, World,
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
    if let Some((terrain, map)) = plan.drawn(at) {
        let mut tile = map
            .build_populated(data, seed)
            .with_context(|| format!("drawing {terrain} by hand"))?;
        ensure!(
            (tile.map.width(), tile.map.height()) == (SECTOR_SIZE, SECTOR_SIZE),
            "invalid size of {terrain}"
        );
        tile.map.section = Some(SiteSection {
            map: terrain.to_owned(),
            origin: Point { x: 0, y: 0 },
            turns: 0,
        });
        tile.map.section_seed = Some(seed);
        return Ok((tile, None));
    }
    let draw_id = if plan
        .wave
        .is_some_and(|w| w.reaches(gates::W_MICROLAB_CONNECTOR_ROTATION))
    {
        super::microlab_connector_id(id, plan.label([at[0], at[1], at[2] + 2]))
    } else {
        std::borrow::Cow::Borrowed(id)
    };
    let drawn = maps.scenario_tile(data, &draw_id, around, (seed, at[2]), plan.labs);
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
    if plan.is_practice() {
        // Nobody lives around a hand-drawn place.
        tile.spawns.retain(|spawn| spawn.kind == SpawnKind::Item);
    } else {
        data.geography()?
            .of_wave(plan.wave)
            .populate(id, seed, &mut tile)?;
    }
    Ok((tile, None))
}

/// How a world on a scenario map starts, whoever chose the map.
struct Settings {
    seed: u64,
    survivor: crate::Survivor,
    wave: crate::Wave,
    scenario_outfits: bool,
    single_layers: bool,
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
        let region_rules = start.wave.reaches(crate::world::gates::OM_REGION_SETTINGS);
        let mut plan = ScenarioMap::find_for_wave(
            data,
            seed,
            start.location,
            start.bordered,
            start.wave,
            region_rules,
        )?;
        plan.extra = start.map_extra.map(|id| (id.to_owned(), start.wave));
        plan.labs = LabRules::of(start.wave);
        let settings = Settings {
            seed,
            survivor: start.survivor,
            wave: start.wave,
            scenario_outfits,
            single_layers,
        };
        let (mut world, id) = Self::on_scenario_map(data, maps, plan, settings)?;
        world.prepare_start_house(start.location.flags.contains("BOARDED"), seed);
        let position = world
            .choose_start_square(seed, start.location.allows_outside())
            .with_context(|| format!("placing survivor in {id}"))?;
        Ok((
            world,
            StartSite {
                map: id,
                position,
                fallback: false,
            },
        ))
    }

    /// A place that was drawn by hand, under the rules of a scenario world.
    /// The survivor starts on the square that the place names.
    pub fn new_practice(
        data: &'a Catalog,
        maps: &MapLibrary,
        ground: Arc<PracticeGround>,
        (seed, survivor, wave): (u64, crate::Survivor, crate::Wave),
    ) -> Result<(Self, StartSite)> {
        let Point { x, y } = ground.start;
        let settings = Settings {
            seed,
            survivor,
            wave,
            scenario_outfits: true,
            single_layers: false,
        };
        let plan = ScenarioMap::practice_for_wave(data, seed, ground, wave)?;
        let (mut world, id) = Self::on_scenario_map(data, maps, plan, settings)?;
        let position = Point {
            x: 2 * SECTOR_SIZE + x,
            y: 2 * SECTOR_SIZE + y,
        };
        ensure!(
            world.map.standing_cost(position).is_some(),
            "the start of {id} is blocked"
        );
        world.player = position;
        Ok((
            world,
            StartSite {
                map: id,
                position,
                fallback: false,
            },
        ))
    }

    /// Draw the area around the start of an overmap and move in.
    fn on_scenario_map(
        data: &'a Catalog,
        maps: &MapLibrary,
        plan: ScenarioMap,
        settings: Settings,
    ) -> Result<(Self, String)> {
        let Settings {
            seed,
            survivor,
            wave,
            scenario_outfits,
            single_layers,
        } = settings;
        let [x, y, z] = plan.start;
        let area = Nearby::blank([(x - 2) * 24, (y - 2) * 24, z]);
        let mut map = area.map(data, true)?;
        let atlas = Arc::new(Atlas {
            scenario: Some(plan),
            ..Default::default()
        });
        let (spawns, unsupported) = area.draw(&mut map, maps, &atlas, seed, Some(wave))?;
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
        world.enable_wave(wave)?;
        world.set_single_layers(single_layers);
        world.set_survivor(survivor)?;
        world.seed_combat(seed);
        area.settle(&mut world, &spawns, true)?;
        world.settle_found_start()?;
        world.tell_open_ground(unsupported);
        Ok((world, id))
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

    /// A place that was drawn for a lesson has only what its author put there.
    pub(in crate::world) fn on_practice_ground(&self) -> bool {
        self.scenario_map().is_some_and(ScenarioMap::is_practice)
    }

    pub(super) fn scenario_map(&self) -> Option<&ScenarioMap> {
        self.unsaved.as_ref()?.atlas.scenario.as_ref()
    }

    pub(in crate::world) fn has_scenario_map(&self) -> bool {
        self.scenario_map().is_some()
    }

    pub(in crate::world) fn scenario_indexed_tiles(&self) -> Vec<(Abs, String)> {
        self.scenario_map()
            .map(|m| {
                m.indexed_tiles()
                    .map(|(at, id)| (at, id.to_owned()))
                    .collect()
            })
            .unwrap_or_default()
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
                area.draw(&mut map, maps, &source.atlas, source.seed, self.wave)
                    .ok()?;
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
    connected_areas_inner(start, areas, false)
}

/// Same check, also allowing vertical jumps within one `[x, y]` column so
/// elevators across undrawn solid levels (`W_SRCF_ELEVATOR_UNVISITED`) pass
/// pre-generation checks; `join_native_floors` then verifies matching shafts.
pub(super) fn connected_areas_with_shafts(start: Abs, areas: &[Abs]) -> bool {
    connected_areas_inner(start, areas, true)
}

fn connected_areas_inner(start: Abs, areas: &[Abs], shafts: bool) -> bool {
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
        if shafts {
            let column: Vec<Abs> = unseen
                .iter()
                .copied()
                .filter(|next| next[0] == area[0] && next[1] == area[1])
                .collect();
            for next in column {
                unseen.remove(&next);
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
        assert!(connected_areas_with_shafts(
            home,
            &[home, [home[0], home[1], -2]]
        ));
        assert!(!connected_areas_with_shafts(
            home,
            &[home, [lower[0], lower[1], -2]]
        ));
    }

    /// What: rotated `4x4_microlab_surface` entrances (`_east`, `_south`, `_west`)
    /// must rotate `microlab_generic_surface_connector` on B2 to align both
    /// `t_elevator` and `t_elevator_control` coordinates, while keeping
    /// `section.map` as `"microlab_generic_surface_connector"` and preserving
    /// unrotated `0.255.0` (pre-gate) behavior behind `W_MICROLAB_CONNECTOR_ROTATION`.
    /// Why: reproduces #506 (`case538` / `case539` seed 17 at `(152, 134)`).
    #[test]
    fn microlab_connector_rotates_to_match_surface_elevator() -> Result<()> {
        let (data, maps) = crate::catalog::checkout::checkout();
        let neighbors = Neighbors::default();
        let coords = |drawn: &GeneratedMap<'_>, want: &str| -> BTreeSet<(u16, u16)> {
            (0..drawn.map.height())
                .flat_map(|y| (0..drawn.map.width()).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    drawn
                        .map
                        .at(Point { x, y })
                        .is_some_and(|c| c.terrain.id == want)
                })
                .collect()
        };
        for (turns, suffix) in ["_north", "_east", "_south", "_west"]
            .into_iter()
            .enumerate()
        {
            let surface_id = format!("microlab_generic_surface{suffix}");
            let surface = maps.scenario_tile(
                data,
                &surface_id,
                &neighbors,
                (17, 0),
                LabRules::CodexMapgenW2B2,
            )?;
            let draw_id = super::super::microlab_connector_id(
                "microlab_generic_surface_connector",
                Some(&surface_id),
            );
            let conn = maps.scenario_tile(
                data,
                &draw_id,
                &neighbors,
                (17, -2),
                LabRules::CodexMapgenW2B2,
            )?;
            assert_eq!(
                coords(&conn, "t_elevator"),
                coords(&surface, "t_elevator"),
                "elevator shafts misaligned for {surface_id}"
            );
            assert_eq!(
                coords(&conn, "t_elevator_control"),
                coords(&surface, "t_elevator_control"),
                "elevator controls misaligned for {surface_id}"
            );
            let sec = conn.map.section.as_ref().context("missing section")?;
            assert_eq!(sec.map, "microlab_generic_surface_connector");
            assert_eq!(usize::from(sec.turns), turns);
        }
        assert!(matches!(
            super::super::microlab_connector_id("microlab_generic_surface_connector", None),
            std::borrow::Cow::Borrowed("microlab_generic_surface_connector")
        ));
        assert!(matches!(
            super::super::microlab_connector_id("lab", Some("microlab_generic_surface_east")),
            std::borrow::Cow::Borrowed("lab")
        ));

        // Verify the production `section()` path on seed 17's east-facing microlab.
        let characters = data.character_catalog()?;
        let location = characters.start_location("sloc_field").context("start")?;
        let mut plan = ScenarioMap::find(data, 17, location, false, true)?;
        let surface_at = [152, 134, 0];
        let b2_at = [152, 134, -2];
        assert_eq!(
            plan.label(surface_at),
            Some("microlab_generic_surface_east")
        );
        assert_eq!(
            plan.label(b2_at),
            Some("microlab_generic_surface_connector")
        );
        plan.wave = Some(crate::Wave::of_release("0.255.0").context("0.255.0")?);
        let (old_b2, _) = section(data, maps, &plan, b2_at, &neighbors)?;
        assert_eq!(old_b2.map.section.as_ref().map(|s| s.turns), Some(0));
        plan.wave = Some(crate::Wave::CURRENT);
        let (surface, _) = section(data, maps, &plan, surface_at, &neighbors)?;
        let (new_b2, _) = section(data, maps, &plan, b2_at, &neighbors)?;
        assert_eq!(new_b2.map.section.as_ref().map(|s| s.turns), Some(1));
        assert_eq!(
            coords(&new_b2, "t_elevator"),
            coords(&surface, "t_elevator")
        );
        assert_eq!(
            coords(&new_b2, "t_elevator_control"),
            coords(&surface, "t_elevator_control")
        );
        Ok(())
    }
}
