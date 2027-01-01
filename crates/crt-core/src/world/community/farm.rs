//! Isherwood deliveries change the corresponding BN section. The visit to
//! Chris keeps the first eastern slot, even after Carlos receives an anvil.
mod cabin;
use super::{site_tiles::Tile, worksites::Worksite, CommunityCatalog, Goal, MissionDefinition};
use crate::{overmap::RegionCoord, Catalog, MapLibrary, Point};
use anyhow::{ensure, Context, Result};
pub(super) use cabin::Cabin;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

const CARLOS: &str = "MISSION_ISHERWOOD_CARLOS_1";
const VISIT: &str = "MISSION_ISHERWOOD_CARLOS_2";
const CHRIS: &str = "MISSION_ISHERWOOD_CHRIS_1";
const EDDIE: &str = "MISSION_ISHERWOOD_EDDIE_1";
const SMITHY: &str = "horse_farm_isherwood_4";
const OUTBUILDING: &str = "rural_outbuilding";
const CABIN: &str = "cabin_isherwood";
const REPAIRS: &str = "cabin_isherwood_update";
const KILNS: &str = "isherwood_outbuilding_kilns";

pub(super) fn update(row: &Value) -> Option<Value> {
    matches!(row["id"].as_str(), Some(CARLOS | EDDIE | CHRIS))
        .then(|| row["end"]["update_mapgen"].clone())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    om_terrain: String,
    set: Vec<Fixture>,
    #[serde(default)]
    place_nested: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    point: String,
    id: String,
    x: u16,
    y: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kilns {
    mapgensize: [u16; 2],
    rows: [String; 24],
    terrain: BTreeMap<char, String>,
    furniture: BTreeMap<char, String>,
    faction_owner: Value,
}

impl Kilns {
    fn append(&self, tiles: &mut Vec<Tile>, data: &Catalog) -> Result<()> {
        ensure!(
            self.mapgensize == [24, 24]
                && self.faction_owner == json!([{"id":"isherwood_family","x":[0,19],"y":[0,19]}]),
            "unexpected Isherwood kiln footprint"
        );
        for (y, row) in self.rows.iter().enumerate() {
            ensure!(row.chars().count() == 24, "invalid Isherwood kiln row");
            for (x, ch) in row.chars().enumerate() {
                if ch == ' ' {
                    continue;
                }
                let terrain = self.terrain.get(&ch);
                let mut furniture = self.furniture.get(&ch).cloned();
                ensure!(
                    terrain.is_some() || furniture.is_some(),
                    "unknown Isherwood kiln symbol"
                );
                if let Some(id) = terrain {
                    let ter = data.terrain(id).context("missing Isherwood terrain")?;
                    // BN removes old furniture when placing a wall. Furniture
                    // from the chunk itself is applied after the terrain.
                    if ter.flags.contains("WALL") && furniture.is_none() {
                        furniture = Some("f_null".into());
                    }
                }
                if let Some(id) = &furniture {
                    ensure!(
                        id == "f_null" || data.furniture(id).is_some(),
                        "missing Isherwood furniture"
                    );
                }
                tiles.push(Tile {
                    at: Point {
                        x: x as u16,
                        y: y as u16,
                    },
                    terrain: terrain.cloned(),
                    furniture,
                });
            }
        }
        Ok(())
    }
}

impl CommunityCatalog {
    /// Carlos sends the survivor to Chris at the first cabin. His son's
    /// separate rescue repairs that same cabin, without granting the anvil.
    pub fn with_cabin_rescue(
        mut self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<Self> {
        if !matches!(selected, Some(CARLOS | VISIT)) {
            return Ok(self);
        }
        let rules = Arc::make_mut(&mut self.0);
        let visit = rules
            .missions
            .get_mut(VISIT)
            .context("missing visit to Chris")?;
        ensure!(
            matches!(&visit.goal, Goal::Person { action: super::PersonGoal::Talk, template, map, .. }
                if template == "isherwood_chris" && map == CABIN),
            "unexpected visit to Chris"
        );
        visit.enable_chain_route();
        let job = rules
            .missions
            .get_mut(CHRIS)
            .context("missing rescue by Chris")?;
        let raw = job
            .site
            .farm_update
            .take()
            .context("missing cabin repair")?;
        job.prepare_cabin(data, maps, seed, raw, RegionCoord::new(1, 0))?;
        Ok(self)
    }

    pub(crate) fn rescue_from_cabin(&self) -> Option<&MissionDefinition> {
        let job = self.missions().get(CHRIS)?;
        (job.farm_destination()?.1 == RegionCoord::new(1, 0)).then_some(job)
    }

    /// Resolve only the selected opening. Starting a later family job never
    /// grants the result of a delivery from a different campaign.
    pub fn with_farm_worksites(
        mut self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<Self> {
        let Some(id @ (CARLOS | EDDIE | CHRIS)) = selected else {
            return Ok(self);
        };
        let rules = Arc::make_mut(&mut self.0);
        let job = rules.missions.get_mut(id).context("missing farm job")?;
        let raw = job.site.farm_update.take().context("missing farm update")?;
        if id == CHRIS {
            job.prepare_cabin(data, maps, seed, raw, RegionCoord::new(2, 0))?;
            return Ok(self);
        }
        let [update] = <[Update; 1]>::deserialize(&raw)?;
        let (map, east, fixtures): (_, _, &[_]) = if id == CARLOS {
            ensure!(
                matches!(&job.goal, Goal::ItemGroup {group,count:1,choices}
                    if group == "anvils_any" && choices == &["anvil", "anvil_bronze"])
                    && job.followup.as_deref() == Some(VISIT)
                    && update.place_nested.is_empty(),
                "unexpected anvil assignment"
            );
            // The shelter contact already represents this mapgen resident.
            if let Some(people) = rules.placements.get_mut(SMITHY) {
                people.retain(|(name, _)| name != "isherwood_carlos");
            }
            (SMITHY, 2, &["f_anvil"])
        } else {
            ensure!(
                matches!(&job.goal, Goal::Item {item,count:120} if item == "rock")
                    && job.followup.as_deref() == Some("MISSION_ISHERWOOD_EDDIE_2")
                    && update.place_nested == [json!({"chunks":[KILNS],"x":0,"y":0})],
                "unexpected stone assignment"
            );
            (
                OUTBUILDING,
                1,
                &["f_kiln_empty", "f_forge_rock", "f_clay_kiln"],
            )
        };
        ensure!(
            update.om_terrain == map
                && job.site.maps.is_empty()
                && update
                    .set
                    .iter()
                    .map(|f| f.id.as_str())
                    .eq(fixtures.iter().copied()),
            "unexpected Isherwood fixtures"
        );
        // update_mapgen executes 'set' before the nested mapgen objects.
        let mut tiles = Vec::new();
        for fixture in update.set {
            ensure!(
                fixture.point == "furniture"
                    && fixture.x < 24
                    && fixture.y < 24
                    && data.furniture(&fixture.id).is_some(),
                "invalid farm fixture"
            );
            tiles.push(Tile {
                at: Point {
                    x: fixture.x,
                    y: fixture.y,
                },
                terrain: None,
                furniture: Some(fixture.id),
            });
        }
        if id == EDDIE {
            Kilns::deserialize(maps.mission_chunk(KILNS)?)?.append(&mut tiles, data)?;
        }
        job.enable_chain_route();
        job.site.report = Some(raw);
        job.site.worksites.push(Worksite {
            map: map.into(),
            region: RegionCoord::new(east, 0),
            z: 0,
            order: 0,
            tiles,
        });
        Ok(self)
    }
}

impl MissionDefinition {
    pub(crate) fn farm_destination(&self) -> Option<(&str, RegionCoord)> {
        if !matches!(self.id.as_str(), CARLOS | EDDIE | CHRIS) {
            return None;
        }
        let site = self.site.worksites.first()?;
        Some((&site.map, site.region))
    }
}

impl MissionDefinition {
    fn prepare_cabin(
        &mut self,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
        raw: Value,
        region: RegionCoord,
    ) -> Result<()> {
        ensure!(
            matches!(&self.goal, Goal::Person { action: super::PersonGoal::Talk, template,
                site: Some(site), map, at: Point { x:18, y:15 } }
                if template == "isherwood_barry" && site == "Mi-Go Scout Tower" && map == "mi-go_scout_tower_3")
                && raw
                    == json!([{"om_terrain":CABIN, "place_nested":[{"chunks":[REPAIRS],"x":3,"y":1}]}]),
            "unexpected Isherwood rescue"
        );
        let chunk = maps.mission_chunk(REPAIRS)?;
        let rows = <[String; 20]>::deserialize(&chunk["rows"])?;
        ensure!(
            chunk["mapgensize"] == json!([20, 20]),
            "invalid cabin footprint"
        );
        let nests = raw[0]["place_nested"]
            .as_array()
            .context("missing cabin update")?;
        ensure!(
            chunk["place_vehicles"]
                == json!([{"vehicle":"uncovered_wagon","x":2,"y":2,"rotation":180,"chance":100,"status":0}])
                && chunk["place_monster"]
                    == json!([{"monster":"mon_horse","x":17,"y":3,"chance":100}]),
            "unexpected cabin transport"
        );
        let generated = maps.factory_layer(data, nests, seed)?;
        self.site.cabin = Some(Cabin::read(generated.spawns)?);
        let mut tiles = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            ensure!(row.chars().count() == 20, "invalid cabin row");
            for (x, symbol) in row.chars().enumerate() {
                let at = Point {
                    x: 3 + x as u16,
                    y: 1 + y as u16,
                };
                let cell = generated.map.at(at).context("invalid cabin tile")?;
                // A symbol can paint only furniture, only ground, or both.
                // The projection's blank floor must never cover the old tile.
                let terrain = chunk["terrain"]
                    .get(symbol.to_string())
                    .map(|_| cell.terrain.id.clone());
                let mut furniture = cell.furniture.map(|f| f.id.clone());
                if terrain.is_some() && cell.terrain.flags.contains("WALL") && furniture.is_none() {
                    furniture = Some("f_null".into());
                }
                ensure!(
                    terrain.is_some() || furniture.is_some(),
                    "unresolved cabin symbol {symbol}"
                );
                tiles.push(Tile {
                    at,
                    terrain,
                    furniture,
                });
            }
        }
        self.enable_chain_route();
        self.site.report = Some(raw);
        self.site.worksites.push(Worksite {
            map: CABIN.into(),
            region,
            z: 0,
            order: 0,
            tiles,
        });
        Ok(())
    }

    pub(crate) fn rescue_tower(&self) -> Option<&str> {
        if self.id != CHRIS || self.farm_destination().is_none() {
            return None;
        }
        match &self.goal {
            Goal::Person { site, .. } => site.as_deref(),
            _ => None,
        }
    }
}
