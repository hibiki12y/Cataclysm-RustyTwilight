//! Standalone projections of procedural starting terrains. Respect the active
//! data directory's OMT declarations, biome weights and population groups.
use super::super::{
    loot::place, paint, spawn::SpawnRolls, spawn_rates::RateRule, weights::Weighted, Spawn,
    SpawnKind,
};
use crate::{overmap::SECTOR_SIZE, random::Random, Catalog, Cell, GeneratedMap, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(super) struct Builtins {
    starts: BTreeMap<String, String>,
    declarations: BTreeMap<String, Value>,
    swamp: Option<Biome>,
    forests: BTreeMap<String, Biome>,
}

#[derive(Debug, Deserialize)]
struct Biome {
    groundcover: BTreeMap<String, u32>,
    components: BTreeMap<String, Component>,
    terrain_furniture: BTreeMap<String, Decoration>,
    item_group: String,
    item_group_chance: u8,
    item_spawn_iterations: u16,
}

#[derive(Debug, Deserialize)]
struct Component {
    sequence: u16,
    chance: u32,
    types: BTreeMap<String, u32>,
}
#[derive(Debug, Deserialize)]
struct Decoration {
    chance: u32,
    furniture: BTreeMap<String, u32>,
}

fn weights(entries: &BTreeMap<String, u32>) -> Result<Weighted<&str>> {
    Weighted::from_counts(
        entries
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(id, &n)| (id.as_str(), n)),
    )
    .map_err(anyhow::Error::msg)
}

fn draw_loot(
    data: &Catalog,
    group: &str,
    at: Point,
    rng: &mut Random,
    out: &mut SpawnRolls,
) -> Result<()> {
    let items = data.item_groups.loot(group, rng, &mut out.group_budget)?;
    // `place` counts every item but the first.
    out.reserve(u16::from(!items.is_empty()))?;
    let start = out.spawns.len();
    place(out, at, items, data, rng, 0, RateRule::Group)?;
    // Old campaigns find these guns without wear and rounds.
    for spawn in &mut out.spawns[start..] {
        spawn.firearm = None;
    }
    Ok(())
}

impl Biome {
    fn generate<'a>(
        &self,
        data: &'a Catalog,
        rng: &mut Random,
        out: &mut SpawnRolls,
    ) -> Result<Vec<Cell<'a>>> {
        let ground = weights(&self.groundcover)?;
        let mut components = self
            .components
            .values()
            .map(|c| Ok((c.sequence, c.chance, weights(&c.types)?)))
            .collect::<Result<Vec<_>>>()?;
        components.sort_by_key(|c| c.0);
        let mut cells = Vec::new();
        for _ in paint::points((SECTOR_SIZE, SECTOR_SIZE)) {
            let mut terrain = data
                .terrain(ground.pick(rng))
                .context("missing swamp ground")?;
            let mut furniture = None;
            for (_, chance, pool) in &components {
                if *chance > 0 && rng.below(u64::from(*chance)) == 0 {
                    let id = *pool.pick(rng);
                    if let Some(tile) = data.terrain(id) {
                        terrain = tile;
                    } else {
                        furniture = Some(
                            data.furniture(id)
                                .with_context(|| format!("unknown biome feature {id}"))?,
                        );
                    }
                    break;
                }
            }
            if let Some(decoration) = self.terrain_furniture.get(&terrain.id) {
                if decoration.chance > 0 && rng.below(u64::from(decoration.chance)) == 0 {
                    let pool = weights(&decoration.furniture)?;
                    furniture = Some(
                        data.furniture(pool.pick(rng))
                            .context("missing water plant")?,
                    );
                }
            }
            cells.push(Cell { terrain, furniture });
        }
        for _ in 0..self.item_spawn_iterations {
            if rng.below(100) < u64::from(self.item_group_chance) {
                let at = Point {
                    x: rng.below(24) as u16,
                    y: rng.below(24) as u16,
                };
                draw_loot(data, &self.item_group, at, rng, out)?;
            }
        }
        Ok(cells)
    }
}

fn underground<'a>(
    data: &'a Catalog,
    mine_exits: Option<[bool; 4]>,
    rng: &mut Random,
    out: &mut SpawnRolls,
) -> Result<Vec<Cell<'a>>> {
    // A standalone mine finale opens north. A placed finale has the exits
    // of the adjoining mine sections. A standalone subway runs north-south.
    let mine = mine_exits.is_some();
    let mut cells = Vec::new();
    for Point { x, y } in paint::points((SECTOR_SIZE, SECTOR_SIZE)) {
        let mut id = if let Some([north, east, south, west]) = mine_exits {
            let chamber = x > 1 + rng.below(3) as u16
                && x < 22 - rng.below(3) as u16
                && y > 1 + rng.below(3) as u16
                && y < 22 - rng.below(3) as u16;
            let vertical = matches!(x, 12 | 13) && ((north && y <= 3) || (south && y >= 20));
            let horizontal = matches!(y, 12 | 13) && ((west && x <= 3) || (east && x >= 20));
            if chamber || vertical || horizontal {
                "t_rock_floor"
            } else {
                "t_rock"
            }
        } else {
            let tie = y % 3 == 1;
            match (x, tie) {
                (4 | 8 | 15 | 19, true) => "t_railroad_track_on_tie",
                (4 | 8 | 15 | 19, false) => "t_railroad_track",
                (3..=9 | 14..=20, true) => "t_railroad_tie",
                (3..=9 | 14..=20, false) => "t_railroad_rubble",
                _ => "t_rock_floor",
            }
        };
        let mut furniture = None;
        if id == "t_rock_floor" && rng.below(if mine { 10 } else { 12 }) == 0 {
            id = "t_moss_underground";
            if rng.below(15) == 0 {
                furniture = Some(
                    data.furniture("f_cave_mushrooms")
                        .context("missing cave mushrooms")?,
                );
            }
        }
        cells.push(Cell {
            terrain: data
                .terrain(id)
                .with_context(|| format!("unknown underground tile {id}"))?,
            furniture,
        });
    }
    if mine {
        ensure!(data.has_item("corpse"), "missing corpse item");
        for _ in 0..(4 + rng.below(5)) {
            let position = Point {
                x: 4 + rng.below(16) as u16,
                y: 4 + rng.below(16) as u16,
            };
            out.reserve(1)?;
            out.spawns
                .push(Spawn::new(SpawnKind::Item, "corpse", position, 1));
            if rng.below(100) < 60 {
                draw_loot(data, "mon_zombie_miner_death_drops", position, rng, out)?;
            }
        }
        data.groups.draw_pack(
            "GROUP_DOG_THING",
            Point {
                x: 12 + rng.below(2) as u16,
                y: 12 + rng.below(2) as u16,
            },
            rng,
            out,
        )?;
    }
    Ok(cells)
}

impl crate::MapLibrary {
    /// Reuse the mine finale's native chamber, dead miners and encounter
    /// while opening the correct entrances when part of an overmap.
    pub(in crate::mapgen) fn mine_finale<'a>(
        data: &'a Catalog,
        exits: [bool; 4],
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let mut rng = Random(seed ^ 0x6269_6f6d_6500_0001);
        let mut out = SpawnRolls::default();
        let cells = underground(data, Some(exits), &mut rng, &mut out)?;
        let mut map = Map::from_cells(data, SECTOR_SIZE, SECTOR_SIZE, cells);
        map.resolve_region(&mut rng);
        out.spawns.retain(|s| data.spawn_enabled(s.kind, &s.id));
        Ok(GeneratedMap {
            map,
            spawns: out.spawns,
        })
    }
}

impl Builtins {
    pub(super) fn target(&self, loc: &str) -> Option<&str> {
        self.starts.get(loc).map(String::as_str)
    }

    pub(super) fn add(&mut self, row: &Value) -> Result<()> {
        let Some(id) = row["id"].as_str() else {
            return Ok(());
        };
        match row["type"].as_str() {
            Some("start_location") => {
                if let Some(terrain) = row["terrain"][0].as_str() {
                    self.starts.insert(id.to_owned(), terrain.to_owned());
                }
            }
            Some("region_settings") if id == "default" => {
                for name in ["forest", "forest_thick"] {
                    if let Some(settings) = row["forest_mapgen_settings"].get(name) {
                        self.forests
                            .insert(name.to_owned(), serde_json::from_value(settings.clone())?);
                    }
                }
                if let Some(settings) = row["forest_mapgen_settings"].get("forest_water") {
                    self.swamp = Some(serde_json::from_value(settings.clone())?);
                }
            }
            Some("overmap_terrain")
                if id == "mine_finale"
                    || (id == "forest_water"
                        && row["mapgen"][0]["method"] == "builtin"
                        && row["mapgen"][0]["name"] == "forest")
                    || (id == "subway"
                        && row["mapgen_straight"][0]["method"] == "builtin"
                        && row["mapgen_straight"][0]["name"] == "subway_straight") =>
            {
                self.declarations
                    .insert(id.to_owned(), row["spawns"].clone());
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn generate<'a>(
        &self,
        data: &'a Catalog,
        location: &str,
        seed: u64,
    ) -> Result<Option<(&str, GeneratedMap<'a>)>> {
        let Some(id) = self.starts.get(location) else {
            return Ok(None);
        };
        let Some(population) = self.declarations.get(id) else {
            return Ok(None);
        };
        let mut rng = Random(seed ^ 0x6269_6f6d_6500_0001);
        let mut out = SpawnRolls::default();
        let cells = match id.as_str() {
            "forest_water" => self
                .swamp
                .as_ref()
                .context("missing swamp biome")?
                .generate(data, &mut rng, &mut out)?,
            "mine_finale" | "subway" => {
                let exits = (id == "mine_finale").then_some([true, false, false, false]);
                underground(data, exits, &mut rng, &mut out)?
            }
            _ => return Ok(None),
        };
        if let Some(group) = population["group"].as_str() {
            if rng.below(100) < population["chance"].as_u64().unwrap_or(0) {
                let [lo, hi] =
                    serde_json::from_value::<[u16; 2]>(population["population"].clone())?;
                ensure!(hi >= lo, "invalid overmap population");
                let mut budget = u64::from(lo) + rng.below(u64::from(hi - lo) + 1);
                while budget > 0 {
                    let at = Point {
                        x: rng.below(24) as u16,
                        y: rng.below(24) as u16,
                    };
                    let cost = data.groups.draw_pack(group, at, &mut rng, &mut out)?;
                    budget = budget.saturating_sub(cost.max(1));
                }
            }
        }
        let mut map = Map::from_cells(data, SECTOR_SIZE, SECTOR_SIZE, cells);
        map.resolve_region(&mut rng);
        out.spawns.retain(|s| data.spawn_enabled(s.kind, &s.id));
        Ok(Some((
            id,
            GeneratedMap {
                map,
                spawns: out.spawns,
            },
        )))
    }
}

impl super::SiteCatalog {
    /// An outdoor mission overlays BN's mapgen update on the regional
    /// groundcover. Named indoor maps retain their own seeded rotation.
    pub(crate) fn field_map<'a>(
        &self,
        data: &'a Catalog,
        maps: &crate::MapLibrary,
        task: &crate::community::Assignment,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        self.mission_map(data, maps, &task.map, &task.updates, seed)
    }

    pub(crate) fn mission_map<'a>(
        &self,
        data: &'a Catalog,
        maps: &crate::MapLibrary,
        terrain: &str,
        updates: &[serde_json::Value],
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        let mut generated = match terrain {
            "field" => {
                let mut body = serde_json::json!({"rows":vec![" ".repeat(24);24],"fill_ter":"t_region_groundcover"});
                if let Some(overlay) = updates.iter().find(|u| u.get("rows").is_some()) {
                    for key in ["rows", "terrain", "furniture", "place_loot"] {
                        if let Some(value) = overlay.get(key) {
                            body[key] = value.clone();
                        }
                    }
                }
                maps.projected_template(data, body, seed)?
            }
            "forest" | "forest_thick" => {
                let mut rng = Random(seed ^ 0x666f_7265_7374);
                let mut out = SpawnRolls::default();
                let cells = self
                    .terrain
                    .forests
                    .get(terrain)
                    .context("missing forest biome")?
                    .generate(data, &mut rng, &mut out)?;
                let mut map = Map::from_cells(data, SECTOR_SIZE, SECTOR_SIZE, cells);
                map.resolve_region(&mut rng);
                out.spawns.retain(|s| data.spawn_enabled(s.kind, &s.id));
                GeneratedMap {
                    map,
                    spawns: out.spawns,
                }
            }
            "lab" | "ice_lab" => super::lab::underground(data, maps, terrain, seed)?,
            _ => maps.build_expedition(data, terrain, seed)?,
        };
        if generated.map.section.is_none() {
            generated.map.section = Some(super::SiteSection {
                map: terrain.to_owned(),
                origin: Point { x: 0, y: 0 },
                turns: 0,
            });
            generated.map.section_seed = Some(seed);
        }
        Ok(generated)
    }
}

pub(crate) struct MissionSpawn<'a> {
    pub spawn: Spawn,
    pub target: bool,
    pub name: Option<&'a str>,
}

impl Map<'_> {
    /// Run the same individual and population rolls as regular mapgen,
    /// retaining the mission's target bit on every member of a drawn pack.
    pub(crate) fn mission_spawns<'t>(
        &self,
        task: &'t crate::community::Assignment,
        seed: u64,
    ) -> Result<Vec<MissionSpawn<'t>>> {
        use crate::community::Objective;
        let mut result = self.roll_mission_spawns(&task.updates, seed)?;
        if let Objective::Hunt { monster, .. } | Objective::Rescue { monster, .. } = &task.action {
            if task.updates.is_empty() {
                result.push(MissionSpawn {
                    spawn: Spawn::new(SpawnKind::Monster, monster, task.at, 1),
                    target: true,
                    name: None,
                });
            }
            ensure!(
                result.iter().any(|roll| roll.target),
                "mission did not generate any targets"
            );
        }
        Ok(result)
    }

    pub(crate) fn roll_mission_spawns<'t>(
        &self,
        updates: &'t [serde_json::Value],
        seed: u64,
    ) -> Result<Vec<MissionSpawn<'t>>> {
        use super::super::{MonsterPlacement, SpawnRule};
        let mut rolled = SpawnRolls::default();
        let mut result = Vec::new();
        let mut rng = Random(seed ^ 0x7175_6573_7473);
        let size = Some((self.width(), self.height()));
        for update in updates {
            for key in ["place_monster", "place_monsters"] {
                for row in update[key].as_array().into_iter().flatten() {
                    let target = row["target"] == true;
                    if key == "place_monsters" {
                        let population: MonsterPlacement = serde_json::from_value(row.clone())?;
                        population.validate(size, self.catalog())?;
                        population.roll(None, self, &mut rng, &mut rolled)?;
                    } else {
                        let mut actor = row.clone();
                        let object = actor.as_object_mut().context("invalid mission actor")?;
                        object.remove("target");
                        object.remove("name");
                        let rule: SpawnRule = serde_json::from_value(actor)?;
                        rule.validate(SpawnKind::Monster, size, self.catalog().into())?;
                        rule.roll(None, self.catalog(), &mut rng, &mut rolled)?;
                    }
                    // BN uses NONE for an unnamed spawn, even when the
                    // sentinel occurs alongside genuine names in one pack.
                    let name = row["name"]
                        .as_str()
                        .filter(|&s| s != "NONE" && !s.is_empty());
                    result.extend(rolled.spawns.drain(..).map(|spawn| MissionSpawn {
                        spawn,
                        target,
                        name,
                    }));
                }
            }
        }
        Ok(result)
    }
}
