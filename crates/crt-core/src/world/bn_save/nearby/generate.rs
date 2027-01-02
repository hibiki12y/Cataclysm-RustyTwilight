//! BN keeps only the submaps that somebody has seen. The import keeps the overmap, so that
//! the rest is drawn again from it and the seed of the game, on every load alike. A save
//! holds only that seed and the list of the areas that were drawn during play.

mod lifts;
mod missions;
mod scenario;

pub use lifts::LiftFloor;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use super::travel::{adjacent, edge};
use super::{valid_id, Abs, BnSave, Nearby, Point, World, SIDE, SUB};
use crate::{
    mapgen::{builtin_section, late_section, open_ground, LabRules, Neighbors, Spawn, SpawnKind},
    overmap::{Vertical, SECTOR_SIZE},
    random::Random,
    world::{gates, items::Items, zones::Zone, WorldNews},
    Catalog, Direction, GeneratedMap, Map, MapLibrary,
};

/// Overmap terrain squares in a side of an overmap, and in a side of an area.
const OVERMAP: i32 = 180;
const OMTS: i32 = 5;
const SQUARES: u32 = (OVERMAP * OVERMAP) as u32;
/// Areas that a game can hold at once before `V_FLIGHT`. A pre-flight save
/// may hold at most 2²² squares.
const MOST_AREAS: usize = 256;

/// Returned by [`World::draw_area`] when a drawn area has zero walkable tiles.
#[derive(Debug)]
struct SolidGround;

impl std::fmt::Display for SolidGround {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the ground beyond is solid")
    }
}

impl std::error::Error for SolidGround {}
/// Areas that a flying game (`V_FLIGHT`) can hold at once, covering 1,000+
/// traversed areas plus upper floors while staying within `WorldSnapshot::MAX_ZONES`.
const FLIGHT_MOST_AREAS: usize = 2048;

fn most_areas_for(wave: Option<crate::Wave>) -> usize {
    if wave.is_some_and(|w| w.reaches(gates::V_FLIGHT)) {
        FLIGHT_MOST_AREAS
    } else {
        MOST_AREAS
    }
}
/// BN spreads a pack no further than this from its mark.
const PACK_REACH: u16 = 3;
/// A monster drawn this near a saved vehicle could stand inside it.
const VEHICLE_REACH: u16 = 8;

/// The overmaps of the imported world as runs of terrain ids.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Atlas {
    /// Regenerated from the character and seed. Serialized BN imports only
    /// contain their original run-length encoded overmap.
    #[serde(skip)]
    scenario: Option<crate::overmap::geography::ScenarioMap>,
    ids: Vec<String>,
    /// Open sides of linear sewers by their full BN id. Earlier imports have
    /// no such connections and must redraw the same ground as before.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    sewers: BTreeMap<String, [bool; 4]>,
    /// Track directions come from the BN ids. Without this marker an older
    /// import must still draw open ground where its survivor could stand.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    subways: bool,
    /// Draw the places that need the map rules of new games, such as a house whose
    /// yard has things beyond its edge. An older import keeps open ground there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    scenario_tiles: bool,
    /// The halls of the Central Lab, which an older import left as open ground.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    central_lab: bool,
    /// Every room of the laboratories, which an older import does not have.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    lab_rooms: bool,
    /// Overmap x, overmap y and height, with pairs of an id and a length.
    layers: Vec<(Abs, Vec<(u16, u16)>)>,
    /// Areas that BN saved and that no path links to the imported ones.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    held: BTreeSet<Abs>,
    /// The import left saved areas out for its limit, so none may be drawn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    capped: bool,
}

impl Atlas {
    /// Keep the 21 layers of one overmap file.
    pub(super) fn read(&mut self, [mx, my]: [i32; 2], layers: &[Vec<(String, u32)>]) -> Result<()> {
        ensure!(layers.len() == 21, "incomplete BN overmap");
        let mut known: BTreeMap<String, u16> = self
            .ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i as u16))
            .collect();
        for (z, layer) in (-10..=10).zip(layers) {
            let mut runs = Vec::with_capacity(layer.len());
            let mut total = 0;
            for (id, n) in layer {
                ensure!(
                    valid_id(id) && *n > 0 && *n <= SQUARES - total,
                    "invalid BN overmap run"
                );
                total += n;
                let next = u16::try_from(known.len()).context("too many BN overmap terrains")?;
                let id = *known.entry(id.clone()).or_insert_with(|| {
                    self.ids.push(id.clone());
                    next
                });
                runs.push((id, *n as u16));
            }
            ensure!(total == SQUARES, "incomplete BN overmap");
            self.layers.push(([mx, my, z], runs));
        }
        self.sewers = self.sewer_exits();
        self.subways = self.has_subways();
        self.scenario_tiles = true;
        self.central_lab = self.has_central_lab();
        self.lab_rooms = true;
        Ok(())
    }

    fn lab_rules(&self, wave: Option<crate::Wave>) -> LabRules {
        if self.lab_rooms {
            if wave.is_some_and(|w| w.reaches(gates::W_CODEX_MAPGEN_W2_B2)) {
                LabRules::CodexMapgenW2B2
            } else if wave.is_some_and(|w| w.reaches(gates::W_CODEX_MAPGEN_W2_B1)) {
                LabRules::CodexMapgenW2B1
            } else if wave.is_some_and(|w| w.reaches(gates::W_CODEX_MAPGEN_B2)) {
                LabRules::CodexMapgenB2
            } else if wave.is_some_and(|w| w.reaches(gates::W_CODEX_MAPGEN_FIXES)) {
                LabRules::CodexMapgenFixes
            } else if wave.is_some_and(|w| w.reaches(gates::W_NEIGHBOR_ROTATION)) {
                LabRules::NeighborRotation
            } else if wave.is_some_and(|w| w.reaches(gates::W_SECURITY_FLOOR)) {
                LabRules::SecurityWing
            } else if wave.is_some_and(|w| w.reaches(gates::W_CRATER_HIGHWAY_MAPGEN)) {
                LabRules::CraterHighway
            } else if wave.is_some_and(|w| w.reaches(gates::W_HIVE_MAPGEN)) {
                LabRules::HiveChunks
            } else {
                LabRules::Beside
            }
        } else if self.central_lab {
            LabRules::Whole
        } else {
            LabRules::Plain
        }
    }

    fn has_subways(&self) -> bool {
        self.ids
            .iter()
            .any(|id| MapLibrary::subway_exits(id).is_some())
    }

    fn has_central_lab(&self) -> bool {
        self.ids.iter().any(|id| late_section(turned(id).0))
    }

    fn sewer_exits(&self) -> BTreeMap<String, [bool; 4]> {
        self.ids
            .iter()
            .filter_map(|id| MapLibrary::sewer_exits(id).map(|exits| (id.clone(), exits)))
            .collect()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    pub(super) fn hold(&mut self, areas: impl Iterator<Item = Abs>, capped: bool) {
        self.held.extend(areas);
        self.capped |= capped;
    }

    pub(in crate::world::bn_save) fn validate(&self) -> Result<()> {
        let mut seen = BTreeSet::new();
        let before_sewers = !self.subways && self.sewers.is_empty();
        ensure!(
            !self.layers.is_empty()
                && self.ids.iter().all(|id| valid_id(id))
                && (!self.subways || self.has_subways())
                && (!self.central_lab || self.has_central_lab())
                && (before_sewers || self.sewers == self.sewer_exits())
                && self.held.iter().all(|&[_, _, z]| (-10..=10).contains(&z))
                && self.layers.iter().all(|(key, runs)| {
                    (-10..=10).contains(&key[2])
                        && seen.insert(*key)
                        && runs
                            .iter()
                            .all(|&(id, n)| n > 0 && usize::from(id) < self.ids.len())
                        && runs.iter().map(|&(_, n)| u32::from(n)).sum::<u32>() == SQUARES
                }),
            "invalid BN overmap record"
        );
        Ok(())
    }

    /// Whether any overmap terrain in an area is not one of these.
    fn describes(&self, [x, y, z]: Abs, plain: &[&str]) -> bool {
        let (x, y) = (x.div_euclid(24), y.div_euclid(24));
        (0..OMTS).any(|dy| (0..OMTS).any(|dx| !plain.contains(&self.label([x + dx, y + dy, z]))))
    }

    /// The terrain of one overmap terrain square. An overmap that BN never made has
    /// BN's default layers: field on the ground, rock below it and air above.
    fn label(&self, [x, y, z]: Abs) -> &str {
        if let Some(id) = self.scenario.as_ref().and_then(|map| map.label([x, y, z])) {
            return id;
        }
        let at = [x.div_euclid(OVERMAP), y.div_euclid(OVERMAP), z];
        let index = (y.rem_euclid(OVERMAP) * OVERMAP + x.rem_euclid(OVERMAP)) as u32;
        let found = self
            .layers
            .iter()
            .find(|(key, _)| *key == at)
            .and_then(|(_, runs)| {
                let mut end = 0;
                runs.iter().find(|&&(_, n)| {
                    end += u32::from(n);
                    index < end
                })
            });
        match found {
            Some(&(id, _)) => &self.ids[usize::from(id)],
            None if z < 0 => "empty_rock",
            None if z > 0 => "open_air",
            None => "field",
        }
    }
}

/// What a game with drawn ground keeps beside its maps.
#[derive(Debug, Clone)]
pub(in crate::world) struct Unsaved {
    atlas: Arc<Atlas>,
    /// A start rule, reconstructed before residents receive physical item ids.
    scenario_outfits: bool,
    /// Read-only terrain drawings never register a visit, spawn or item.
    pub(in crate::world) previews: Arc<crate::world::senses::EdgeCache>,
    seed: u64,
    /// The areas that were drawn during play.
    areas: BTreeSet<Abs>,
    /// The terrains that the player was told to be open ground.
    told: BTreeSet<String>,
}

/// The saved part of [`Unsaved`]. The overmap and the seed belong to the game.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct UnsavedState {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    areas: BTreeSet<Abs>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    told: BTreeSet<String>,
}

/// The overmap direction and the quarter turns of a terrain id such as `house_01_east`.
fn turned(id: &str) -> (&str, u16) {
    // The ends of a road name their open side, not a turn.
    if id.starts_with("road_") {
        return (id, 0);
    }
    ["_north", "_east", "_south", "_west"]
        .iter()
        .zip(0..)
        .find_map(|(end, turns)| Some((id.strip_suffix(end)?, turns)))
        .unwrap_or((id, 0))
}

fn around(atlas: &Atlas, [x, y, z]: Abs) -> Neighbors {
    let mut around = Neighbors::default();
    for (side, dx, dy, dz) in [
        ("north", 0, -1, 0),
        ("east", 1, 0, 0),
        ("south", 0, 1, 0),
        ("west", -1, 0, 0),
        ("north_east", 1, -1, 0),
        ("south_east", 1, 1, 0),
        ("south_west", -1, 1, 0),
        ("north_west", -1, -1, 0),
        ("above", 0, 0, 1),
        ("below", 0, 0, -1),
    ] {
        around.set(side, atlas.label([x + dx, y + dy, z + dz]));
    }
    around
}

/// Rotate `microlab_generic_surface_connector` (marked `NO_ROTATE` in BN data)
/// to match the directional `microlab_generic_surface_{east,south,west}`
/// entrance directly above it on `z + 2` so both elevator shafts align (#506).
fn microlab_connector_id<'a>(
    id: &'a str,
    above_surface: Option<&str>,
) -> std::borrow::Cow<'a, str> {
    if id == "microlab_generic_surface_connector" {
        if let Some(suffix) = above_surface
            .and_then(|s| s.strip_prefix("microlab_generic_surface"))
            .filter(|s| matches!(*s, "_east" | "_south" | "_west"))
        {
            return std::borrow::Cow::Owned(format!("{id}{suffix}"));
        }
    }
    std::borrow::Cow::Borrowed(id)
}

/// One overmap terrain square, and its id where CRT cannot draw it.
fn section<'a>(
    data: &'a Catalog,
    maps: &MapLibrary,
    atlas: &Atlas,
    at: Abs,
    seed: u64,
    wave: Option<crate::Wave>,
) -> Result<(GeneratedMap<'a>, Option<String>)> {
    if let Some(plan) = &atlas.scenario {
        return scenario::section(data, maps, plan, at, &around(atlas, at));
    }
    let [x, y, z] = at.map(|n| u64::from(n as u32));
    let seed =
        Random(seed ^ Random(x | y << 32).next() ^ Random(z ^ 0x756e_7361_7665).next()).next();
    let raw_id = atlas.label(at);
    let draw_id = if wave.is_some_and(|w| w.reaches(gates::W_MICROLAB_CONNECTOR_ROTATION)) {
        microlab_connector_id(raw_id, Some(atlas.label([at[0], at[1], at[2] + 2])))
    } else {
        std::borrow::Cow::Borrowed(raw_id)
    };
    let id = draw_id.as_ref();
    let (base, turns) = turned(id);
    let around = around(atlas, at);
    if let Ok(Some(drawn)) = builtin_section(data, base, &around, seed) {
        return Ok((drawn, None));
    }
    if maps.has_ruled(data, base) {
        let rotate_neighbors = wave.is_some_and(|w| w.reaches(gates::W_NEIGHBOR_ROTATION));
        if let Ok(drawn) =
            maps.build_on_with_rotation(data, base, seed, &around, turns, rotate_neighbors)
        {
            if (drawn.map.width(), drawn.map.height()) == (SECTOR_SIZE, SECTOR_SIZE) {
                return Ok((drawn, None));
            }
        }
    }
    let labs = atlas.lab_rules(wave);
    if labs >= LabRules::Whole && late_section(base) {
        if let Ok(drawn) = maps.scenario_tile(data, id, &around, (seed, at[2]), labs) {
            return Ok((drawn, None));
        }
    }
    if let Some(&sides) = atlas.sewers.get(id) {
        if let Ok(drawn) = MapLibrary::connected_sewer(data, sides, &around, seed) {
            return Ok((drawn, None));
        }
    }
    if let Some(sides) = MapLibrary::subway_exits(id).filter(|_| atlas.subways) {
        if let Ok(drawn) = MapLibrary::connected_subway(data, sides, &around, seed) {
            return Ok((drawn, None));
        }
    }
    if atlas.scenario_tiles {
        if let Ok(drawn) = maps.scenario_tile(data, id, &around, (seed, at[2]), labs) {
            return Ok((drawn, None));
        }
    }
    Ok((open_ground(data)?, Some(base.to_owned())))
}

impl Nearby {
    /// Whether BN saved the submap of a square.
    pub(super) fn saved(&self, p: Point) -> bool {
        self.chunks
            .iter()
            .any(|c| c.at.x == p.x / SUB * SUB && c.at.y == p.y / SUB * SUB)
    }

    /// The submaps of one of the 25 overmap terrain squares that BN never saved.
    pub(super) fn unsaved(&self, omt: u16) -> impl Iterator<Item = Point> + '_ {
        let (x, y) = (omt % 5 * SECTOR_SIZE, omt / 5 * SECTOR_SIZE);
        [(0, 0), (SUB, 0), (0, SUB), (SUB, SUB)]
            .into_iter()
            .map(move |(dx, dy)| Point {
                x: x + dx,
                y: y + dy,
            })
            .filter(|&p| !self.saved(p))
    }

    /// An area of which BN saved nothing.
    fn blank(origin: Abs) -> Self {
        Self {
            origin,
            chunks: Vec::new(),
            conditions: None,
            actors: Default::default(),
            boarding: None,
            grab: None,
            held: None,
            fleet: Vec::new(),
            ground: Vec::new(),
            references: BTreeMap::new(),
            carried: Vec::new(),
            extras: None,
            fish_traps: Vec::new(),
            runs: Vec::new(),
        }
    }

    /// Draw what BN never saved of this area: the terrain first, then what lies on it.
    /// Returns the terrains that became open ground.
    fn draw(
        &self,
        map: &mut Map<'_>,
        maps: &MapLibrary,
        atlas: &Atlas,
        seed: u64,
        wave: Option<crate::Wave>,
    ) -> Result<(Vec<Spawn>, BTreeSet<String>)> {
        let mut spawns = Vec::new();
        let mut unsupported = BTreeSet::new();
        let mut present = 0u128;
        let mut sections = Vec::new();
        let [x, y, z] = self.origin;
        for omt in 0..(OMTS * OMTS) as u16 {
            let missing: Vec<_> = self.unsaved(omt).collect();
            if missing.is_empty() {
                continue;
            }
            let (col, row) = (omt % 5, omt / 5);
            let at = [
                x.div_euclid(24) + i32::from(col),
                y.div_euclid(24) + i32::from(row),
                z,
            ];
            let (generated, unknown) = section(map.catalog(), maps, atlas, at, seed, wave)?;
            unsupported.extend(unknown);
            let origin = Point {
                x: col * SECTOR_SIZE,
                y: row * SECTOR_SIZE,
            };
            let keep = |p: Point| {
                missing.contains(&Point {
                    x: p.x / SUB * SUB,
                    y: p.y / SUB * SUB,
                })
            };
            if atlas.scenario.is_some() {
                if let Some(mut part) = generated.map.section.clone() {
                    part.origin = origin;
                    sections.push(part);
                }
            }
            map.paste_unsaved(origin, &generated.map, keep);
            for p in &missing {
                present |= 1 << (p.y / SUB * 10 + p.x / SUB);
            }
            spawns.extend(generated.spawns.into_iter().filter_map(|mut spawn| {
                spawn.position = Point {
                    x: origin.x + spawn.position.x,
                    y: origin.y + spawn.position.y,
                };
                keep(spawn.position).then_some(spawn)
            }));
        }
        if !sections.is_empty() {
            map.floor_sections = sections.into();
        }
        if let Some(floor) = &mut map.native {
            Arc::make_mut(floor).saved |= present;
        }
        let updated = super::travel::connections(map, atlas.scenario.is_some());
        if let Some(floor) = &mut map.native {
            Arc::make_mut(floor).connections = updated;
        }
        Ok((spawns, unsupported))
    }

    /// Items and monsters of the drawn ground. BN leaves out what finds no square.
    fn settle(&self, world: &mut World<'_>, spawns: &[Spawn], scenario: bool) -> Result<()> {
        for spawn in spawns.iter().filter(|s| s.kind == SpawnKind::Item) {
            if scenario || spawn.position != world.player {
                // A square that holds no items refuses them.
                let _ = world.place_generated_spawn(spawn);
            }
        }
        for group in spawns.iter().filter(|s| s.kind == SpawnKind::Monster) {
            let [mx, my] = [group.position.x, group.position.y];
            let respect = world.in_wave(gates::W_SPAWN_NO_FLOOR);
            let flies = world
                .map
                .catalog()
                .monster_definition(&group.id)
                .is_some_and(|d| d.flags.contains("FLIES"));
            let can_stand = |p: Point| {
                p.x < SIDE
                    && p.y < SIDE
                    && world.map.standing_cost(p).is_some()
                    && (!respect
                        || flies
                        || world
                            .map
                            .at(p)
                            .is_some_and(|c| !c.terrain.has_flag("NO_FLOOR")))
            };
            let mut squares: Vec<_> = if respect {
                let mut seen = BTreeSet::new();
                let mut queue = std::collections::VecDeque::new();
                queue.push_back(group.position);
                while let Some(cur) = queue.pop_front() {
                    let near = cur.x.abs_diff(mx).max(cur.y.abs_diff(my)) <= PACK_REACH;
                    if !near {
                        continue;
                    }
                    let seed_anchor = cur == group.position
                        && world.map.at(cur).is_some_and(|c| c.terrain.cost > 0);
                    if seed_anchor || can_stand(cur) {
                        // Seed neighbors from a passable-terrain anchor even if furniture sits on it,
                        // but never expand past walls or NO_FLOOR for non-fliers.
                        for y in cur.y.saturating_sub(1)..=(cur.y + 1).min(SIDE - 1) {
                            for x in cur.x.saturating_sub(1)..=(cur.x + 1).min(SIDE - 1) {
                                let p = Point { x, y };
                                if p.x.abs_diff(mx).max(p.y.abs_diff(my)) <= PACK_REACH
                                    && can_stand(p)
                                    && seen.insert(p)
                                {
                                    queue.push_back(p);
                                }
                            }
                        }
                    }
                }
                if can_stand(group.position) {
                    seen.insert(group.position);
                }
                seen.into_iter()
                    .filter(|&p| {
                        !self.saved(p)
                            && p != world.player
                            && !self.fleet.iter().any(|v| v.within(p, VEHICLE_REACH))
                    })
                    .collect()
            } else {
                let near = |p: &Point| p.x.abs_diff(mx).max(p.y.abs_diff(my)) <= PACK_REACH;
                (my.saturating_sub(PACK_REACH)..=my + PACK_REACH)
                    .flat_map(|y| {
                        (mx.saturating_sub(PACK_REACH)..=mx + PACK_REACH)
                            .map(move |x| Point { x, y })
                    })
                    .filter(near)
                    .filter(|&p| {
                        p.x < SIDE
                            && p.y < SIDE
                            && !self.saved(p)
                            && p != world.player
                            && !self.fleet.iter().any(|v| v.within(p, VEHICLE_REACH))
                            && can_stand(p)
                    })
                    .collect()
            };
            squares.sort_by_key(|p| (p.x.abs_diff(mx).max(p.y.abs_diff(my)), p.y, p.x));
            let mut left = group.count;
            for p in squares {
                if left == 0 {
                    break;
                }
                if !world.zombies.iter().any(|m| m.position == p) {
                    if let Ok(index) = world.spawn_native_monster(p, &group.id, false) {
                        if group.friendly {
                            world.zombies[index].mapgen_friendly = true;
                        }
                        left -= 1;
                    }
                }
            }
        }
        Ok(())
    }
}

/// What the builder of an imported world needs to draw.
pub(super) struct Drawing<'a> {
    pub(super) maps: &'a MapLibrary,
    atlas: Arc<Atlas>,
    seed: u64,
}

impl Drawing<'_> {
    /// Draw the unsaved ground of one area into the world that holds it.
    pub(super) fn fill(&self, world: &mut World<'_>, area: &Nearby) -> Result<BTreeSet<String>> {
        let (spawns, unsupported) = area.draw(
            &mut world.map,
            self.maps,
            &self.atlas,
            self.seed,
            world.wave,
        )?;
        area.settle(world, &spawns, false)?;
        Ok(unsupported)
    }
}

impl BnSave {
    /// As [`BnSave::populate_nearby`], and draw the ground that BN never saved from the
    /// overmap and `seed`. An import without the overmap keeps its rock.
    pub fn populate_nearby_drawing(
        &self,
        world: &mut World<'_>,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<()> {
        let Some(atlas) = self
            .atlas
            .as_ref()
            .filter(|_| self.in_wave(gates::B_UNSAVED_AREAS))
        else {
            return self.populate_nearby(world);
        };
        ensure!(maps.has_rules(), "drawn ground needs the start maps");
        atlas.validate()?;
        let atlas = Arc::new(Atlas::clone(atlas));
        let drawing = Drawing {
            maps,
            atlas: atlas.clone(),
            seed,
        };
        let mut next = world.clone();
        next.unsaved = Some(Box::new(Unsaved {
            atlas: atlas.clone(),
            scenario_outfits: false,
            previews: Default::default(),
            seed,
            areas: BTreeSet::new(),
            told: BTreeSet::new(),
        }));
        let mut unsupported = BTreeSet::new();
        self.populate_with(&mut next, Some(&drawing), &mut unsupported)?;
        next.tell_open_ground(unsupported);
        *world = next;
        Ok(())
    }
}

impl<'a> World<'a> {
    fn tell_open_ground(&mut self, terrains: BTreeSet<String>) {
        let told = self.unsaved.as_ref().map(|u| u.told.clone());
        for id in terrains {
            let news = WorldNews::OpenGround(id.clone());
            if !told.as_ref().is_some_and(|t| t.contains(&id)) && !self.has_news(&news) {
                self.tell_news(news);
            }
        }
    }

    /// The player has read that this terrain is open ground.
    pub(in crate::world) fn told_open_ground(&mut self, id: &str) {
        if let Some(unsaved) = &mut self.unsaved {
            unsaved.told.insert(id.to_owned());
        }
    }

    pub(in crate::world) fn unsaved_state(&self) -> Option<UnsavedState> {
        self.unsaved
            .as_ref()
            .filter(|u| !u.areas.is_empty() || !u.told.is_empty())
            .map(|u| UnsavedState {
                areas: u.areas.clone(),
                told: u.told.clone(),
            })
    }

    /// Check a loaded save against the drawn areas and take what the player has read.
    pub(in crate::world) fn restore_unsaved(&mut self, saved: Option<&UnsavedState>) -> Result<()> {
        const MOST_TOLD: usize = 4096;
        let none = UnsavedState::default();
        let saved = saved.unwrap_or(&none);
        ensure!(
            saved.told.len() <= MOST_TOLD && saved.told.iter().all(|id| valid_id(id)),
            "invalid drawn BN terrain notice"
        );
        let Some(unsaved) = &mut self.unsaved else {
            ensure!(
                saved.areas.is_empty() && saved.told.is_empty(),
                "unexpected drawn BN areas"
            );
            return Ok(());
        };
        ensure!(unsaved.areas == saved.areas, "changed drawn BN areas");
        unsaved.told = saved.told.clone();
        for id in &saved.told {
            self.drop_news(&WorldNews::OpenGround(id.clone()));
        }
        Ok(())
    }

    /// The area beside, above or below this one that is not there yet but can be drawn.
    fn undrawn(&self, side: usize) -> Option<(String, Abs)> {
        let origin = self.map.native.as_ref()?.origin;
        self.undrawn_area(adjacent(origin, side))
    }

    fn most_areas(&self) -> usize {
        most_areas_for(self.wave)
    }

    fn undrawn_area(&self, target: Abs) -> Option<(String, Abs)> {
        let unsaved = self.unsaved.as_ref()?;
        let start = self
            .zone_map(self.initial_zone_id())?
            .native
            .as_ref()?
            .origin;
        let id = self.native_zone_name(target, start);
        (!unsaved.atlas.capped
            && !unsaved.atlas.held.contains(&target)
            && (-10..=10).contains(&target[2])
            && self.zone_map(&id).is_none()
            && self.visited_zones().count() < self.most_areas())
        .then_some((id, target))
    }

    /// Cover overmap grids around `center` up to `radius` OMTs (debug tools).
    pub(in crate::world) fn cover_overmap(&mut self, center: Abs, radius: i32) -> Result<()> {
        ensure!(
            center[0].unsigned_abs() <= crate::world::debug_tools::MAX_DEBUG_OMT_COORD as u32
                && center[1].unsigned_abs()
                    <= crate::world::debug_tools::MAX_DEBUG_OMT_COORD as u32
                && (0..=crate::world::debug_tools::DEBUG_REVEAL_RADIUS).contains(&radius),
            "invalid overmap cover request"
        );
        let data = self.map.catalog();
        let unsaved = self.unsaved.as_mut().context("no scenario overmap")?;
        if let Some(plan) = &mut Arc::make_mut(&mut unsaved.atlas).scenario {
            plan.cover(data, center, radius)?;
        }
        Ok(())
    }

    /// Re-cover the start area and saved debug reveals after checking bounds.
    fn cover_debug_overmaps(&mut self, saved: &crate::WorldSnapshot) -> Result<()> {
        let max = crate::world::debug_tools::MAX_REVEALED_OVERMAPS;
        let revealed: Vec<[i32; 3]> = saved.debug_revealed_overmaps().take(max + 1).collect();
        ensure!(revealed.len() <= max, "too many revealed overmap areas");
        let start = self
            .zone_map(self.initial_zone_id())
            .and_then(|m| m.native.as_ref())
            .context("missing native start")?
            .origin;
        let radius = crate::world::debug_tools::DEBUG_REVEAL_RADIUS;
        self.cover_overmap(
            [start[0].div_euclid(24), start[1].div_euclid(24), 0],
            radius,
        )?;
        for [cx, cy, z] in revealed {
            ensure!(
                cx.unsigned_abs() <= crate::world::debug_tools::MAX_DEBUG_OMT_COORD as u32
                    && cy.unsigned_abs() <= crate::world::debug_tools::MAX_DEBUG_OMT_COORD as u32
                    && (z == crate::world::debug_tools::ALL_Z_LEVELS || (-10..=10).contains(&z)),
                "invalid revealed overmap entry"
            );
            self.cover_overmap([cx, cy, 0], radius)?;
        }
        Ok(())
    }

    /// Materialize a `5×5`-aligned scenario area for debug teleport without
    /// requiring adjacency to an already visited zone.
    pub(in crate::world) fn ensure_debug_zone(
        &mut self,
        maps: &MapLibrary,
        id: &str,
        origin: Abs,
    ) -> Result<()> {
        let unsaved = self.unsaved.as_ref().context("no drawn ground")?;
        ensure!(
            !unsaved.atlas.capped
                && (-10..=10).contains(&origin[2])
                && self.visited_zones().count() < self.most_areas(),
            "cannot materialize zone {id}"
        );
        self.draw_beside(maps, id.to_owned(), origin, (None, true))
    }

    /// Draw the area and keep it as one that the survivor has not entered.
    /// Open air is enough for the deck of a vehicle.
    fn draw_area(
        &mut self,
        maps: &MapLibrary,
        id: &str,
        origin: Abs,
        place_distant: bool,
        for_deck: bool,
    ) -> Result<()> {
        let data = self.map.catalog();
        let unsaved = self.unsaved.as_mut().context("no drawn ground")?;
        if unsaved.atlas.scenario.is_some() {
            let [x, y, z] = origin;
            let center = [x.div_euclid(24) + 2, y.div_euclid(24) + 2, z];
            if let Some(plan) = &mut Arc::make_mut(&mut unsaved.atlas).scenario {
                plan.cover(data, center, 15)?;
            }
        }
        let area = Nearby::blank(origin);
        let mut map = area.map(data, true)?;
        let (spawns, unsupported) =
            area.draw(&mut map, maps, &unsaved.atlas, unsaved.seed, self.wave)?;
        let seed = unsaved.seed;
        let at = (0..SIDE)
            .flat_map(|y| (0..SIDE).map(move |x| Point { x, y }))
            .find(|&p| map.standing_cost(p).is_some())
            .or_else(|| for_deck.then(|| super::floors::air(&map))?)
            .ok_or(SolidGround)?;
        let mut new = World::above_ground(map, at)?;
        new.wave = self.wave;
        new.items.native_inventory = self.items.native_inventory;
        let [x, y, z] = origin.map(|n| u64::from(n as u32));
        new.seed_combat(seed ^ Random(x | y << 32).next() ^ z);
        area.settle(&mut new, &spawns, unsaved.atlas.scenario.is_some())?;
        if let Some(plan) = &unsaved.atlas.scenario {
            missions::populate(&mut new, plan)?;
        }
        if self.gun_wear && !new.gun_mods_enabled {
            new.prepare_gun_mods()?;
        }
        new.settle_found(self)?;
        let limit = self.quantity_limit();
        let ground = self
            .items
            .register_ground(std::mem::take::<Items>(&mut new.items), limit)?;
        self.adopt_drop_states(&new, id);
        self.zones.parked.insert(
            id.to_owned(),
            Arc::new(Zone {
                ground,
                map: new.map,
                player: new.player,
                monsters: new.zombies,
                unplaced: new.unplaced_monsters,
                charger: new.charger,
                paused_at: self.elapsed_moves,
            }),
        );
        self.promote_scouted(id, origin);
        if place_distant {
            self.place_distant_in_zone(id, origin, false)?;
            self.draw_scenario_vehicle(id)?;
        }
        self.unsaved
            .as_mut()
            .expect("checked above")
            .areas
            .insert(origin);
        self.tell_open_ground(unsupported);
        Ok(())
    }

    /// Give a visible neighbor the same population and floor services it
    /// would have on entry, without crossing, searching or advancing time.
    /// Stage the entire change so an inaccessible floor or failed spawn
    /// leaves neither entities nor item identities behind.
    fn draw_neighbor(
        &mut self,
        maps: &MapLibrary,
        id: String,
        origin: Abs,
        for_deck: bool,
    ) -> Result<()> {
        self.draw_beside(maps, id, origin, (Some(origin), for_deck))
    }

    /// `walked` is the area itself, unless somebody comes through the air.
    fn draw_beside(
        &mut self,
        maps: &MapLibrary,
        id: String,
        origin: Abs,
        (walked, for_deck): (Option<Abs>, bool),
    ) -> Result<()> {
        let Some(seed) = self
            .scenario_seed()
            .filter(|_| self.in_wave(gates::B_SCENARIO_NEIGHBORS))
        else {
            return self.draw_area(maps, &id, origin, true, for_deck);
        };
        let mut next = self.clone();
        next.draw_area(maps, &id, origin, true, for_deck)?;
        next.join_native_floors(walked)?;
        let area = next
            .zones
            .parked
            .get(&id)
            .context("missing neighbor")?
            .clone();
        next.register_bare_traps(&id, &area.map);
        next.register_bare_environment(&id, &area.map);
        drop(area);
        // Do not let vehicle placement or a modified worksite observe the
        // map at the square reserved solely for returning to this area.
        let senses = next.senses.take();
        next.with_parked_area(&id, |world| -> Result<()> {
            world.refresh_vehicle_sight();
            let now = world.elapsed_moves;
            world.enter_settlement(now);
            world.advance_lifecycle(now, false);
            if world.community_enabled() {
                world.populate_neighbor_residents(seed)?;
            }
            if world.vehicles_enabled() {
                let sections = world.scenario_sections();
                world.populate_vehicle_sections(sections.as_deref(), seed)?;
            }
            Ok(())
        })
        .context("missing neighboring floor")??;
        next.senses = senses;
        next.refresh_vehicle_sight();
        next.begin_offscreen(id);
        *self = next;
        Ok(())
    }

    /// A preview can be solid, disconnected or beyond the area budget.
    /// Such terrain still participates in line of sight and map memory.
    pub(in crate::world) fn populate_scenario_neighbor(
        &mut self,
        maps: &MapLibrary,
        origin: Abs,
    ) -> bool {
        let Some((id, origin)) = self.undrawn_area(origin) else {
            return false;
        };
        self.draw_neighbor(maps, id, origin, false).is_ok()
    }

    /// Draw the ground that held furniture, or the survivor who leads it, comes
    /// to with this step. Ground that cannot be drawn stays an obstacle.
    pub fn draw_furniture_way(&mut self, maps: &MapLibrary, dir: Direction) {
        for origin in self.furniture_ahead(dir) {
            self.populate_scenario_neighbor(maps, origin);
        }
    }

    /// Draw the area beyond a border of this one, if BN never saved it.
    pub fn draw_native_neighbor(&mut self, maps: &MapLibrary, dir: Direction) -> Result<()> {
        let next = match border(dir) {
            Some(side) => self.undrawn(side),
            None => self
                .scenario_diagonal(dir)
                .and_then(|(target, _)| self.undrawn_area(target)),
        };
        match next {
            Some((id, origin)) => self.draw_neighbor(maps, id, origin, false),
            None => Ok(()),
        }
    }

    /// Draw an area that BN never saved, whatever leads there.
    pub(in crate::world) fn draw_native_area(
        &mut self,
        maps: &MapLibrary,
        origin: Abs,
    ) -> Result<()> {
        match self.undrawn_area(origin) {
            Some((id, origin)) => self.draw_neighbor(maps, id, origin, true),
            None => Ok(()),
        }
    }

    /// Draw the floor that the stairs under the survivor lead to, if BN never saved it.
    pub fn draw_native_floor(&mut self, maps: &MapLibrary, dir: Vertical) -> Result<()> {
        match self.undrawn_floor(dir) {
            Some((id, origin)) => self.draw_area(maps, &id, origin, true, false),
            None => Ok(()),
        }
    }

    fn undrawn_floor(&self, dir: Vertical) -> Option<(String, Abs)> {
        self.map.native.as_ref()?;
        self.can_start_vertical(dir).then_some(())?;
        self.undrawn(usize::from(dir == Vertical::Up))
    }

    /// Whether the stairs lead to a floor that is drawn on the way.
    pub fn can_draw_native_floor(&self, dir: Vertical) -> bool {
        self.undrawn_floor(dir).is_some()
    }

    /// The border square and the landing toward ground that is drawn on the way.
    pub(super) fn undrawn_exit(&self, dir: Direction) -> Option<(Point, Abs)> {
        let unsaved = self.unsaved.as_ref()?;
        let landing = |target: Abs, to: Point| {
            let x = target[0] + i32::from(to.x);
            let y = target[1] + i32::from(to.y);
            let omt = [x.div_euclid(24), y.div_euclid(24), target[2]];
            (!matches!(unsaved.atlas.label(omt), "empty_rock" | "rock" | "open_air"))
                .then_some([x, y, target[2]])
        };
        if let Some((target, to)) = self.scenario_diagonal(dir) {
            self.undrawn_area(target)?;
            self.map.standing_cost(self.player)?;
            return Some((self.player, landing(target, to)?));
        }
        let side = border(dir)?;
        let (_, target) = self.undrawn(side)?;
        let along = if side < 4 {
            self.player.y
        } else {
            self.player.x
        };
        let n = (0..SIDE)
            .filter(|&n| {
                self.map.standing_cost(edge(side, n)).is_some()
                    && landing(target, edge(side ^ 1, n)).is_some()
            })
            .min_by_key(|&n| n.abs_diff(along))?;
        Some((edge(side, n), landing(target, edge(side ^ 1, n))?))
    }

    /// Whether play drew this area, instead of the import.
    pub(super) fn drew_area(&self, origin: Abs) -> bool {
        self.unsaved
            .as_ref()
            .is_some_and(|u| u.areas.contains(&origin))
    }

    /// What the overmap says of the floor over or under a visited area:
    /// `None` without an overmap, else whether a map of a building or of the
    /// ground describes any part of it. BN has bare rock and open air elsewhere.
    pub(in crate::world) fn described_floor(&self, zone: &str, dir: Vertical) -> Option<bool> {
        let unsaved = self.unsaved.as_ref()?;
        let origin = self.zone_map(zone)?.native.as_ref()?.origin;
        let next = adjacent(origin, usize::from(dir == Vertical::Up));
        Some(unsaved.atlas.describes(next, &["open_air", "empty_rock"]))
    }

    /// Whether the overmap has nothing but open air in this area.
    pub(in crate::world) fn all_air(&self, origin: Abs) -> bool {
        self.unsaved
            .as_ref()
            .is_some_and(|u| !u.atlas.describes(origin, &["open_air"]))
    }

    /// Draw the floor over or under a visited area from the overmap. `None`
    /// where BN saved a floor that the import left out.
    pub(in crate::world) fn draw_floor_beside(
        &mut self,
        maps: &MapLibrary,
        zone: &str,
        dir: Vertical,
    ) -> Result<Option<String>> {
        self.draw_floor_beside_with(maps, zone, dir, false)
    }

    /// Draw the floor under a visited area for a ledge check, accepting an
    /// all-open-air slice when `VEH_DECKS` is active so intermediate levels
    /// stay connected on reload.
    pub(in crate::world) fn draw_ledge_floor_below(
        &mut self,
        maps: &MapLibrary,
        zone: &str,
    ) -> Result<Option<String>> {
        self.draw_floor_beside_with(maps, zone, Vertical::Down, self.in_wave(gates::VEH_DECKS))
    }

    fn draw_floor_beside_with(
        &mut self,
        maps: &MapLibrary,
        zone: &str,
        dir: Vertical,
        for_deck: bool,
    ) -> Result<Option<String>> {
        let origin = self
            .zone_map(zone)
            .and_then(|m| m.native.as_ref())
            .context("not an area of a BN world")?
            .origin;
        let next = adjacent(origin, usize::from(dir == Vertical::Up));
        let Some((id, origin)) = self.undrawn_area(next) else {
            return Ok(None);
        };
        self.draw_beside(maps, id.clone(), origin, (None, for_deck))?;
        Ok(Some(id))
    }

    /// The ground beside the column of the active area, drawn if nobody has
    /// been there. `None` where nothing tells what is there.
    pub(in crate::world) fn ground_beside(
        &mut self,
        maps: Option<&MapLibrary>,
        dir: Direction,
    ) -> Result<Option<String>> {
        let origin = self
            .map
            .native
            .as_ref()
            .context("not an area of a BN world")?
            .origin;
        let start = self
            .zone_map(self.initial_zone_id())
            .and_then(|m| m.native.as_ref())
            .context("missing native start")?
            .origin;
        let Some(side) = border(dir) else {
            return Ok(None);
        };
        let [x, y, _] = adjacent(origin, side);
        let ground = [x, y, 0];
        let id = self.native_zone_name(ground, start);
        if self.zone_map(&id).is_none() {
            let (Some(maps), Some((id, ground))) = (maps, self.undrawn_area(ground)) else {
                return Ok(None);
            };
            self.draw_beside(maps, id, ground, (None, false))?;
        }
        Ok(Some(id))
    }

    /// The areas that a save says were drawn during play.
    pub(in crate::world) fn drawn_areas(state: Option<&UnsavedState>) -> Vec<Abs> {
        state.map_or_else(Vec::new, |s| s.areas.iter().copied().collect())
    }

    /// Draw again the areas of a save, before the save is restored into this fresh world.
    pub fn redraw_native_areas(
        &mut self,
        saved: &crate::WorldSnapshot,
        maps: &MapLibrary,
    ) -> Result<()> {
        let areas = Self::drawn_areas(saved.unsaved());
        let scenario_debug = saved.debug_menu_unlocked()
            && self
                .unsaved
                .as_ref()
                .is_some_and(|u| u.atlas.scenario.is_some());
        if areas.is_empty() {
            if scenario_debug {
                self.cover_debug_overmaps(saved)?;
            }
            return Ok(());
        }
        let unsaved = self.unsaved.as_ref().context("unexpected drawn BN areas")?;
        let most = self.most_areas().min(most_areas_for(saved.wave()));
        ensure!(
            !unsaved.atlas.capped
                && areas.len() < most
                && self.visited_zones().count() + areas.len() <= most,
            "unexpected drawn BN areas"
        );
        let held = unsaved.atlas.held.clone();
        let start = self
            .zone_map(self.initial_zone_id())
            .and_then(|m| m.native.as_ref())
            .context("missing native start")?
            .origin;
        // Every scenario area was reached from the start. Reject missing
        // intermediate areas before generating any distant overmaps. An
        // imported world may have additional roots in its original save.
        if unsaved.atlas.scenario.is_some() && !saved.debug_menu_unlocked() {
            let connected = if self.in_wave(gates::W_SRCF_ELEVATOR_UNVISITED) {
                scenario::connected_areas_with_shafts(start, &areas)
            } else {
                scenario::connected_areas(start, &areas)
            };
            ensure!(connected, "disconnected scenario areas");
        }
        if scenario_debug {
            self.cover_debug_overmaps(saved)?;
        }
        // A save can name a floor that is there only for a deck.
        let for_deck = self.in_wave(gates::VEH_DECKS);
        for origin in areas {
            let [x, y, z] = origin;
            ensure!(
                (-10..=10).contains(&z)
                    && !held.contains(&origin)
                    && x.unsigned_abs() <= 2_000_000_000
                    && y.unsigned_abs() <= 2_000_000_000
                    && x.abs_diff(start[0]) % u32::from(SIDE) == 0
                    && y.abs_diff(start[1]) % u32::from(SIDE) == 0,
                "invalid drawn BN area"
            );
            let id = self.native_zone_name(origin, start);
            ensure!(self.zone_map(&id).is_none(), "duplicate drawn BN area");
            self.draw_area(maps, &id, origin, false, for_deck)?;
        }
        Ok(())
    }

    /// The overmap terrain under a square of the current area, where the import has none.
    pub fn drawn_terrain(&self, p: Point) -> Option<&str> {
        let unsaved = self.unsaved.as_ref()?;
        let [x, y, z] = self.map.absolute_position(p)?;
        Some(unsaved.atlas.label([x.div_euclid(24), y.div_euclid(24), z]))
    }
}

fn border(dir: Direction) -> Option<usize> {
    match dir {
        Direction::West => Some(2),
        Direction::East => Some(3),
        Direction::North => Some(4),
        Direction::South => Some(5),
        _ => None,
    }
}

impl World<'_> {
    pub(super) fn draws_native_ground(&self) -> bool {
        self.wave.is_some_and(|w| w.reaches(gates::B_UNSAVED_AREAS)) && self.unsaved.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Wave, WorldSnapshot};
    use serde_json::json;

    fn test_world(wave: Wave) -> (World<'static>, &'static MapLibrary) {
        let (world, maps) = crate::world::settlement::construction::aloft::tests::shelter(wave)
            .expect("shelter world");
        (world, maps)
    }

    fn insert_parked_zones(world: &mut World<'static>, total: usize) {
        let data = crate::catalog::checkout::data();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": ["."],
            "fill_ter": "t_dirt",
        }))
        .expect("tiny map spec");
        let base_map = spec.build(data).expect("tiny map");
        let template = Arc::new(Zone {
            map: base_map,
            player: Point { x: 0, y: 0 },
            ground: crate::world::items::Ground::empty(),
            monsters: Vec::new(),
            unplaced: 0,
            charger: None,
            paused_at: 0,
        });
        let have = world.visited_zones().count();
        for i in have..total {
            world
                .zones
                .parked
                .insert(format!("pad_{i}"), Arc::clone(&template));
        }
    }

    /// Checks: `FLIGHT_MOST_AREAS` (2,048) raises the native area budget for
    /// `V_FLIGHT` worlds so 1,000+ traversed areas remain drawable while keeping
    /// pre-flight (`0.220.0`) worlds at `MOST_AREAS` (256) and enforcing the
    /// cap at 2,048 and on `redraw_native_areas`. Why: flying crosses far more
    /// areas than walking, yet pre-flight saves and `MAX_ZONES` limits must stay
    /// intact. How: check constants and `most_areas_for`, fill parked zones to
    /// 256 / 1,001 / 2,048 and probe `undrawn_area`, then verify
    /// `redraw_native_areas` rejects 256 areas pre-flight and 2,048 in flight.
    #[test]
    fn flight_area_budget_allows_over_1000_areas_and_caps_safely() -> Result<()> {
        let pre = Wave::of_release("0.220.0").context("0.220.0")?;
        assert_eq!(most_areas_for(None), MOST_AREAS);
        assert_eq!(most_areas_for(Some(pre)), MOST_AREAS);
        assert_eq!(most_areas_for(Some(Wave::CURRENT)), FLIGHT_MOST_AREAS);
        assert_eq!(FLIGHT_MOST_AREAS, 2048);
        const _: () = assert!(FLIGHT_MOST_AREAS < WorldSnapshot::MAX_ZONES);

        let (mut old, _maps) = test_world(pre);
        let origin = old.map.native.as_ref().context("native")?.origin;
        let east = [origin[0] + i32::from(SIDE), origin[1], origin[2]];
        insert_parked_zones(&mut old, MOST_AREAS);
        assert!(
            old.undrawn_area(east).is_none(),
            "pre-flight world stops at MOST_AREAS"
        );

        let (mut flying, maps) = test_world(Wave::CURRENT);
        let f_origin = flying.map.native.as_ref().context("native")?.origin;
        let f_east = [f_origin[0] + i32::from(SIDE), f_origin[1], f_origin[2]];
        insert_parked_zones(&mut flying, MOST_AREAS);
        assert!(
            flying.undrawn_area(f_east).is_some(),
            "V_FLIGHT world draws past MOST_AREAS"
        );
        insert_parked_zones(&mut flying, 1001);
        assert!(
            flying.undrawn_area(f_east).is_some(),
            "V_FLIGHT world draws past 1,000 traversed areas"
        );
        insert_parked_zones(&mut flying, FLIGHT_MOST_AREAS);
        assert!(
            flying.undrawn_area(f_east).is_none(),
            "V_FLIGHT world stops at FLIGHT_MOST_AREAS"
        );

        let with_areas = |snap: &WorldSnapshot, areas: BTreeSet<Abs>| -> Result<WorldSnapshot> {
            let mut val = serde_json::to_value(snap)?;
            val["unsaved"] = serde_json::to_value(UnsavedState {
                areas,
                told: BTreeSet::new(),
            })?;
            Ok(serde_json::from_value(val)?)
        };

        // Pre-flight snapshot with MOST_AREAS drawn entries is rejected even
        // when restored into a V_FLIGHT world (min of both wave budgets).
        let (mut fresh_pre, _) = test_world(pre);
        let pre_areas: BTreeSet<Abs> = (1..=MOST_AREAS as i32)
            .map(|i| [origin[0] + i * i32::from(SIDE), origin[1], origin[2]])
            .collect();
        let snap_pre = with_areas(&fresh_pre.snapshot()?, pre_areas)?;
        assert!(fresh_pre.redraw_native_areas(&snap_pre, maps).is_err());

        let (mut fresh_flight, _) = test_world(Wave::CURRENT);
        assert!(fresh_flight.redraw_native_areas(&snap_pre, maps).is_err());

        // V_FLIGHT snapshot with FLIGHT_MOST_AREAS entries is rejected.
        let over_areas: BTreeSet<Abs> = (1..=FLIGHT_MOST_AREAS as i32)
            .map(|i| [f_origin[0] + i * i32::from(SIDE), f_origin[1], f_origin[2]])
            .collect();
        let snap_over = with_areas(&fresh_flight.snapshot()?, over_areas)?;
        assert!(fresh_flight.redraw_native_areas(&snap_over, maps).is_err());
        Ok(())
    }

    /// Generated non-flying monsters must stay off NO_FLOOR tiles and inside
    /// enclosing walls when `W_SPAWN_NO_FLOOR` is active (#396), while flying
    /// monsters and pre-gate saves keep the prior open-air spread.
    #[test]
    fn settle_keeps_non_flying_monsters_on_floor_and_inside_walls() -> Result<()> {
        let data = crate::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_open_air","name":"open air","symbol":" ","move_cost":2,"flags":["TRANSPARENT","NO_FLOOR"]},
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["FLAT"]},
                {"type":"terrain","id":"t_rock_wall","name":"rock wall","symbol":"#","move_cost":0,"flags":["NOITEM"]},
                {"type":"MONSTER","id":"mon_walker","name":"walker","hp":10,"speed":100,"flags":["SEES"]},
                {"type":"MONSTER","id":"mon_flier","name":"flier","hp":10,"speed":100,"flags":["SEES","FLIES"]}
            ])
            .to_string(),
        )?;
        let data: &'static Catalog = Box::leak(Box::new(data));
        let air = data.terrain("t_open_air").context("air")?;
        let floor = data.terrain("t_floor").context("floor")?;
        let wall = data.terrain("t_rock_wall").context("wall")?;
        let make_world =
            |wave: Wave, z: i8, outer: &'static crate::Definition| -> Result<World<'static>> {
                let mut cells = vec![
                    crate::Cell {
                        terrain: air,
                        furniture: None,
                    };
                    usize::from(SIDE) * usize::from(SIDE)
                ];
                for y in 9..=15u16 {
                    for x in 9..=15u16 {
                        let is_outer = x == 9 || x == 15 || y == 9 || y == 15;
                        let is_wall = !is_outer && (x == 10 || x == 14 || y == 10 || y == 14);
                        cells[usize::from(y) * usize::from(SIDE) + usize::from(x)].terrain =
                            if is_outer {
                                outer
                            } else if is_wall {
                                wall
                            } else {
                                floor
                            };
                    }
                }
                cells[20 * usize::from(SIDE) + 20].terrain = floor;
                let mut map = Map::from_cells(data, SIDE, SIDE, cells);
                map.set_elevation(z);
                let mut w = World::new(map, Point { x: 20, y: 20 })?;
                w.enable_wave(wave)?;
                w.set_survivor(crate::Survivor::new(data))?;
                Ok(w)
            };
        let area = Nearby::blank([0, 0, 3]);
        let anchor = Point { x: 12, y: 12 };

        // Gated: non-flying walker stays strictly inside the 3x3 floor room (9 tiles max),
        // never spilling across walls onto the outer balcony (`floor`).
        let mut w = make_world(Wave::CURRENT, 3, floor)?;
        area.settle(
            &mut w,
            &[Spawn::new(SpawnKind::Monster, "mon_walker", anchor, 25)],
            false,
        )?;
        assert_eq!(w.zombies.len(), 9);
        assert!(w.zombies.iter().all(|m| {
            (11..=13).contains(&m.position.x)
                && (11..=13).contains(&m.position.y)
                && w.map
                    .at(m.position)
                    .is_some_and(|c| !c.terrain.has_flag("NO_FLOOR"))
        }));

        // Gated: flying monster inside walls also stays behind walls (no wall-clip).
        let mut wf = make_world(Wave::CURRENT, 3, floor)?;
        area.settle(
            &mut wf,
            &[Spawn::new(SpawnKind::Monster, "mon_flier", anchor, 25)],
            false,
        )?;
        assert_eq!(wf.zombies.len(), 9);

        // Gated: flying monster spawned directly over NO_FLOOR at z=0 CAN use it.
        // (`insert_monster` requires `standing_cost`, which rejects NO_FLOOR above z=0.)
        let mut wo = make_world(Wave::CURRENT, 0, air)?;
        area.settle(
            &mut wo,
            &[Spawn::new(
                SpawnKind::Monster,
                "mon_flier",
                Point { x: 30, y: 30 },
                5,
            )],
            false,
        )?;
        assert_eq!(wo.zombies.len(), 5);

        // Gated: non-flying walker at z=0 never spawns onto NO_FLOOR terrain.
        let mut wz0 = make_world(Wave::CURRENT, 0, air)?;
        area.settle(
            &mut wz0,
            &[Spawn::new(
                SpawnKind::Monster,
                "mon_walker",
                Point { x: 30, y: 30 },
                5,
            )],
            false,
        )?;
        assert_eq!(wz0.zombies.len(), 0);

        // Pre-gate 0.243.0 preserves legacy spread across walls onto the outer balcony
        // and onto NO_FLOOR at z=0.
        let mut old = make_world(Wave::of_release("0.243.0").context("0.243.0")?, 3, floor)?;
        area.settle(
            &mut old,
            &[Spawn::new(SpawnKind::Monster, "mon_walker", anchor, 25)],
            false,
        )?;
        assert!(old.zombies.len() > 9);
        let mut old_z0 = make_world(Wave::of_release("0.243.0").context("0.243.0")?, 0, air)?;
        area.settle(
            &mut old_z0,
            &[Spawn::new(
                SpawnKind::Monster,
                "mon_walker",
                Point { x: 30, y: 30 },
                5,
            )],
            false,
        )?;
        assert_eq!(old_z0.zombies.len(), 5);
        Ok(())
    }
}
