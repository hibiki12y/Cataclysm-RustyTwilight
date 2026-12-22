//! Tacoma's jobs update several parts of the same overmap special. Resolve
//! local BN coordinates while preparing the route, before the first hand-in.
mod arrivals;
mod north;
use super::{
    data::effects, site_tiles::Tile, worksites::Worksite, CommunityCatalog, MissionDefinition,
};
use crate::{
    overmap::{RegionCoord, SiteCatalog},
    random::Random,
    Catalog, Cell, MapLibrary, Point,
};
use anyhow::{ensure, Context, Result};
pub(super) use arrivals::{Arrival, Receipt};
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

const PROSPECTUS: &str = "MISSION_FREE_MERCHANTS_EVAC_3";

/// The foreman builds the clinic and bar before their residents can extend
/// them. Nurse and bartender deliveries never overlap each other.
pub(super) fn stage(id: &str) -> Option<u16> {
    let (line, step) = id.strip_prefix("MISSION_RANCH_")?.rsplit_once('_')?;
    let n = step.parse::<u16>().ok()?;
    match (line, n) {
        ("FOREMAN", 1..=17) => Some(n),
        ("NURSE", 1..=9 | 11) => Some(100 + n),
        ("BARTENDER", 1..=5) => Some(200 + n),
        _ => None,
    }
}

impl MissionDefinition {
    pub(crate) fn ranch_works(&self) -> bool {
        self.site.ranch_works
    }
}

impl CommunityCatalog {
    /// Select a single shared ranch. Accepting a later step directly does
    /// not give the player the buildings or people from earlier reports.
    pub fn with_ranch_works(
        self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<Self> {
        self.prepare_ranch(selected, data, maps, seed, false)
    }

    fn prepare_ranch(
        mut self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
        whole: bool,
    ) -> Result<Self> {
        let Some(selected) = selected else {
            return Ok(self);
        };
        let (first, x) = match selected {
            "MISSION_FREE_MERCHANTS_EVAC_1" => (1, 3),
            "MISSION_FREE_MERCHANTS_EVAC_2" => (1, 2),
            PROSPECTUS => (1, 1),
            _ => match stage(selected) {
                Some(n) if !matches!(n, 111 | 205) => (n, 1),
                _ => return Ok(self),
            },
        };
        let sites = data.site_catalog()?.ranch_works(whole)?;
        let region = RegionCoord::new(x, 0);
        let rules = Arc::make_mut(&mut self.0);
        let anchor = if stage(selected).is_some() {
            selected
        } else {
            PROSPECTUS
        };
        let start = rules
            .missions
            .get_mut(anchor)
            .context("missing Tacoma mission")?;
        start.site.ranch_works = true;
        start.site.whole_ranch = whole;
        if anchor != PROSPECTUS {
            ensure!(start.site.maps.is_empty(), "unexpected Tacoma destination");
            start.enable_chain_route();
            start.site.maps.push("ranch_camp".into());
        }
        for (id, job) in &mut rules.missions {
            let Some(order) = stage(id) else { continue };
            let reached = match order {
                1..=17 => first <= order,
                101..=111 => first <= 11 || (101..=order).contains(&first),
                _ => first <= 16 || (201..=order).contains(&first),
            };
            if !reached {
                continue;
            }
            // Include later reports and the two residents' independent
            // projects in the route fingerprint without reserving extra maps.
            job.enable_chain_route();
            let raw = job
                .site
                .ranch_update
                .take()
                .context("missing Tacoma source")?;
            if matches!(order, 101 | 103 | 111 | 205) {
                ensure!(raw.is_null(), "unexpected Tacoma update");
                continue;
            }
            let mut rolls = Random(seed ^ 0x7461_636f_6d61 ^ u64::from(order));
            let mut plan = Plan {
                data,
                maps,
                sites: &sites,
                region,
                order,
                rolls: &mut rolls,
            };
            for row in effects(&raw) {
                let (site, arrival) = plan.read(row)?;
                if !arrival.is_empty() {
                    ensure!(
                        site.z == 0
                            && arrival
                                .staff
                                .iter()
                                .all(|(_, name)| rules.templates.contains_key(name)),
                        "invalid Tacoma resident or floor"
                    );
                    job.site.ranch_arrivals.push(arrival);
                }
                job.site.worksites.push(site);
            }
            ensure!(!job.site.worksites.is_empty(), "empty Tacoma stage");
            job.site.report = Some(raw);
        }
        Ok(self)
    }
}

struct Plan<'a> {
    data: &'a Catalog,
    maps: &'a MapLibrary,
    sites: &'a SiteCatalog,
    region: RegionCoord,
    order: u16,
    rolls: &'a mut Random,
}

#[derive(Deserialize)]
struct Chunk {
    mapgensize: [u16; 2],
    rows: Vec<String>,
    #[serde(default)]
    terrain: BTreeMap<char, String>,
    #[serde(default)]
    furniture: BTreeMap<char, String>,
    #[serde(default)]
    remove_all: BTreeMap<char, Value>,
}

fn point(row: &Value) -> Result<Point> {
    let p = Point {
        x: u16::deserialize(&row["x"])?,
        y: u16::deserialize(&row["y"])?,
    };
    ensure!(p.x < 24 && p.y < 24, "Tacoma point outside section");
    Ok(p)
}

impl Plan<'_> {
    fn tile(&mut self, at: Point, terrain: Option<&str>, furniture: Option<&str>) -> Result<Tile> {
        ensure!(
            terrain.is_some() || furniture.is_some(),
            "missing Tacoma symbol"
        );
        let mut cell = Cell {
            terrain: self
                .data
                .terrain(terrain.unwrap_or("t_dirt"))
                .context("invalid Tacoma terrain")?,
            furniture: furniture
                .filter(|&s| s != "f_null")
                .map(|id| self.data.furniture(id).context("invalid Tacoma furniture"))
                .transpose()?,
        };
        self.data
            .region
            .apply(self.data, std::slice::from_mut(&mut cell), self.rolls);
        Ok(Tile {
            at,
            terrain: terrain.map(|_| cell.terrain.id.clone()),
            furniture: furniture.map(|_| {
                cell.furniture
                    .map_or("f_null", |f| f.id.as_str())
                    .to_owned()
            }),
        })
    }

    fn read(&mut self, row: &Value) -> Result<(Worksite, Arrival)> {
        let map = row["om_terrain"]
            .as_str()
            .context("missing Tacoma section")?;
        let z = self
            .sites
            .ranch_elevation(map)
            .context("unknown Tacoma section")?;
        let mut tiles = Vec::new();
        let mut arrival = Arrival::new(map);
        arrival.read(self, row, Point { x: 0, y: 0 }, [24, 24])?;
        for change in row["set"].as_array().into_iter().flatten() {
            let from = point(change)?;
            let (to, layer) = if let Some(layer) = change.get("square") {
                (
                    Point {
                        x: u16::deserialize(&change["x2"])?,
                        y: u16::deserialize(&change["y2"])?,
                    },
                    layer,
                )
            } else {
                (from, &change["point"])
            };
            ensure!(
                (from.x..24).contains(&to.x) && (from.y..24).contains(&to.y),
                "invalid Tacoma rectangle"
            );
            let id = change["id"].as_str().context("missing Tacoma change")?;
            ensure!(
                layer == "terrain" || layer == "furniture",
                "unknown Tacoma layer"
            );
            for y in from.y..=to.y {
                for x in from.x..=to.x {
                    tiles.push(self.tile(
                        Point { x, y },
                        (layer == "terrain").then_some(id),
                        (layer == "furniture").then_some(id),
                    )?);
                }
            }
        }
        for item in row["place_furniture"].as_array().into_iter().flatten() {
            tiles.push(self.tile(point(item)?, None, item["furn"].as_str())?);
        }
        for nest in row["place_nested"].as_array().into_iter().flatten() {
            let [name] = nest["chunks"]
                .as_array()
                .map(Vec::as_slice)
                .context("missing Tacoma chunk")?
            else {
                anyhow::bail!("unexpected Tacoma variation")
            };
            let source = self
                .maps
                .mission_chunk(name.as_str().context("invalid Tacoma chunk")?)?;
            let chunk = Chunk::deserialize(source)?;
            let [width, height] = chunk.mapgensize;
            let start = point(nest)?;
            ensure!(
                (1..=24 - start.x).contains(&width)
                    && (1..=24 - start.y).contains(&height)
                    && chunk.rows.len() == usize::from(height),
                "invalid Tacoma footprint"
            );
            arrival.read(self, source, start, chunk.mapgensize)?;
            for (y, line) in chunk.rows.iter().enumerate() {
                ensure!(
                    line.chars().count() == usize::from(width),
                    "invalid Tacoma row"
                );
                for (x, glyph) in line.chars().enumerate() {
                    if glyph == ' ' {
                        continue;
                    }
                    let at = Point {
                        x: start.x + x as u16,
                        y: start.y + y as u16,
                    };
                    if chunk.remove_all.contains_key(&glyph) {
                        arrival.clear.push(at);
                    }
                    let terrain = chunk.terrain.get(&glyph).map(String::as_str);
                    let furniture = chunk
                        .furniture
                        .get(&glyph)
                        .map(String::as_str)
                        .or_else(|| chunk.remove_all.contains_key(&glyph).then_some("f_null"));
                    tiles.push(self.tile(at, terrain, furniture)?);
                }
            }
        }
        Ok((
            Worksite {
                map: map.into(),
                region: self.region,
                z,
                order: self.order,
                tiles,
            },
            arrival,
        ))
    }
}
