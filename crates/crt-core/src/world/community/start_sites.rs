//! The second layer of a BN assignment can place objects away from the
//! primary target. Keep those layers in the campaign's source fingerprint.
use super::{Assignment, CommunityCatalog, Goal, MissionDefinition, World};
use crate::{
    overmap::{SiteCatalog, SECTOR_SIZE},
    random::Random,
    Catalog, GeneratedMap, MapLibrary, Point, TrapPlacement,
};
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::sync::Arc;

const CAMP: &str = "MISSION_FREE_MERCHANTS_EVAC_2";
const MINES: &str = "MISSION_OLD_GUARD_REP_1";
const GUARD: &str = "MISSION_OLD_GUARD_REP_2";
const RADIO: &str = "MISSION_ROBOFAC_MERC_1_RADIO";
const TOWER: &str = "robofac_radio_leech";
const HUNTER: &str = "scavenger_hunter";

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) enum StartSite {
    Camp,
    Guard(Point),
    Tower { pavement: Vec<Point> },
}

/// The normal field projection retains only a subset of mapgen. Reject
/// unhandled additions before silently producing an incomplete mission.
fn require_layer(layer: &Value, keys: &[&str]) -> Result<()> {
    let object = layer.as_object().context("invalid mission layer")?;
    ensure!(
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key)),
        "unsupported mission layer"
    );
    Ok(())
}

impl CommunityCatalog {
    pub fn with_mission_start_sites(
        mut self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<Self> {
        let jobs: &[&str] = match selected {
            Some("MISSION_FREE_MERCHANTS_EVAC_1" | CAMP) => &[CAMP],
            Some(MINES) => &[MINES, GUARD],
            Some(GUARD) => &[GUARD],
            Some(RADIO) => &[RADIO],
            _ => return Ok(self),
        };
        let rules = Arc::make_mut(&mut self.0);
        for &id in jobs {
            let mission = rules
                .missions
                .get_mut(id)
                .context("missing mission start site")?;
            if id == MINES {
                ensure!(
                    matches!(&mission.goal,Goal::Person{map,..} if map=="bandit_cabin"),
                    "invalid cabin destination"
                );
                let [layer] = mission.site.updates.as_slice() else {
                    anyhow::bail!("invalid cabin updates")
                };
                require_layer(layer, &["set", "place_npcs"])?;
                let rows = layer["set"]
                    .as_array()
                    .filter(|v| v.len() == 4)
                    .context("missing cabin mines")?;
                for row in rows {
                    require_layer(row, &["point", "id", "x", "y"])?;
                    let p = Point {
                        x: serde_json::from_value(row["x"].clone())?,
                        y: serde_json::from_value(row["y"].clone())?,
                    };
                    ensure!(
                        row["point"] == "trap"
                            && row["id"] == "tr_landmine_buried"
                            && p.x < SECTOR_SIZE
                            && p.y < SECTOR_SIZE
                            && !mission.site.mines.contains(&p),
                        "invalid cabin mine"
                    );
                    mission.site.mines.push(p);
                }
                mission.enable_chain_route();
                continue;
            }
            let Goal::Assignment(task) = &mut mission.goal else {
                anyhow::bail!("invalid start assignment")
            };
            let layers = if id == CAMP { 1 } else { 2 };
            ensure!(task.updates.len() == layers, "invalid mission update count");
            let first = &task.updates[0];
            task.extra = Some(match id {
                CAMP => {
                    require_layer(
                        first,
                        &[
                            "rows",
                            "terrain",
                            "furniture",
                            "traps",
                            "fields",
                            "place_loot",
                            "place_npcs",
                            "place_vehicles",
                        ],
                    )?;
                    ensure!(
                        task.map == "field"
                            && first["traps"] == json!({"R":"tr_rollmat","F":"tr_fur_rollmat"})
                            && first["fields"] == json!({"b":{"field":"fd_blood","intensity":1}}),
                        "invalid campsite markings"
                    );
                    let cars = first["place_vehicles"]
                        .as_array()
                        .filter(|v| v.len() == 4)
                        .context("missing campsite vehicles")?;
                    let catalog = data.vehicle_catalog()?;
                    for car in cars {
                        let name = car["vehicle"].as_str().context("missing camp vehicle")?;
                        ensure!(
                            catalog.prototypes().contains_key(name)
                                && ["x", "y"]
                                    .iter()
                                    .all(|key| car[key].as_u64().is_some_and(|i| i < 24)),
                            "invalid campsite vehicle"
                        );
                    }
                    StartSite::Camp
                }
                GUARD => {
                    require_layer(first, &["om_terrain", "place_npcs"])?;
                    ensure!(
                        task.map == "evac_center_19"
                            && task.updates.get(1)
                                == Some(&json!({
                                    "om_terrain":"evac_center_7","place_npcs":[{"class":HUNTER,"x":[9,15],"y":[9,15]}]
                                }))
                            && rules.templates.contains_key(HUNTER),
                        "invalid guard witness"
                    );
                    let mut rng = Random(seed ^ 0x6775_6172_645f_6e70);
                    StartSite::Guard(Point {
                        x: 9 + rng.below(7) as u16,
                        y: 9 + rng.below(7) as u16,
                    })
                }
                RADIO => {
                    require_layer(first, &["place_monster"])?;
                    ensure!(
                        task.map == "radio_tower_1"
                            && task.updates.get(1)
                                == Some(&json!({"place_nested":[{"chunks":[TOWER],"x":0,"y":0}]})),
                        "invalid radio nest"
                    );
                    let nest = maps.mission_chunk(TOWER)?;
                    require_layer(nest, &["mapgensize", "rows", "terrain", "monster"])?;
                    ensure!(
                        nest["mapgensize"] == json!([24, 24])
                            && nest["terrain"] == json!({"@":"t_pavement"}),
                        "invalid radio footprint"
                    );
                    let mut pavement = vec![];
                    let mut spawns = vec![];
                    for (p, key) in symbols(nest)? {
                        if key == '@' {
                            pavement.push(p);
                            continue;
                        }
                        let mut actor = nest["monster"][key.to_string()].clone();
                        ensure!(
                            actor["monster"].is_string() && actor.get("target").is_none(),
                            "invalid radio occupant"
                        );
                        actor["x"] = p.x.into();
                        actor["y"] = p.y.into();
                        spawns.push(actor);
                    }
                    ensure!(
                        !spawns.is_empty() && !pavement.is_empty(),
                        "empty radio nest"
                    );
                    // Use the ordinary spawn rolls, excluding these extra actors
                    // from the mission's marked target slots.
                    task.updates.push(json!({"place_monster":spawns}));
                    StartSite::Tower { pavement }
                }
                _ => unreachable!(),
            });
            mission.enable_chain_route();
        }
        Ok(self)
    }
}

fn symbols(layer: &Value) -> Result<Vec<(Point, char)>> {
    let rows = layer["rows"]
        .as_array()
        .filter(|v| v.len() == 24)
        .context("missing mission rows")?;
    let mut result = vec![];
    for (y, row) in rows.iter().enumerate() {
        let line = row
            .as_str()
            .filter(|s| s.chars().count() == 24)
            .context("invalid mission row")?;
        for (x, ch) in line.chars().enumerate() {
            if ch != ' ' {
                result.push((
                    Point {
                        x: x as u16,
                        y: y as u16,
                    },
                    ch,
                ));
            }
        }
    }
    Ok(result)
}

impl MissionDefinition {
    pub(crate) fn has_start_site(&self) -> bool {
        !self.site.mines.is_empty()
            || matches!(&self.goal, Goal::Assignment(task) if task.extra.is_some())
    }

    /// An assassination at an existing cabin is a person objective.
    /// The trap placements rotate with that cabin, before it is visited.
    pub(crate) fn place_start_mines(
        &self,
        map: &mut crate::Map<'_>,
        section: &crate::overmap::SiteSection,
    ) -> Result<()> {
        for &p in &self.site.mines {
            let position = section.translate(p).context("invalid cabin orientation")?;
            let id = &map
                .catalog()
                .trap("tr_landmine_buried")
                .context("missing mission mine")?
                .id;
            map.initial_traps.retain(|t| t.position != position);
            map.initial_traps.push(TrapPlacement { position, id });
        }
        Ok(())
    }

    pub(in crate::world) fn start_vehicles(&self) -> Option<&Value> {
        let Goal::Assignment(task) = &self.goal else {
            return None;
        };
        matches!(task.extra, Some(StartSite::Camp)).then(|| &task.updates[0]["place_vehicles"])
    }
}

impl Assignment {
    pub(crate) fn start_map<'a>(
        &self,
        sites: &SiteCatalog,
        data: &'a Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<GeneratedMap<'a>> {
        if matches!(self.extra, Some(StartSite::Guard(_))) {
            let floor = sites
                .guard_post()?
                .build_floor(data, maps, &self.map, 0, seed)?;
            let mut generated = floor.generated;
            generated.map.section = Some(
                floor
                    .sections
                    .into_iter()
                    .find(|s| s.map == self.map)
                    .context("missing guard section")?,
            );
            generated.map.section_seed = Some(seed);
            return Ok(generated);
        }
        let mut generated = sites.field_map(data, maps, self, seed)?;
        let Some(extra) = &self.extra else {
            return Ok(generated);
        };
        let map = &mut generated.map;
        let section = map.section.clone().context("missing mission sector")?;
        let at = |p| {
            section
                .translate(p)
                .context("mission placement outside section")
        };
        let mut traps = vec![];
        match extra {
            StartSite::Camp => {
                let row = &self.updates[0];
                for (pos, glyph) in symbols(row)? {
                    let key = glyph.to_string();
                    if let Some(id) = row["traps"][&key].as_str() {
                        traps.push((at(pos)?, id));
                    }
                    if let Some(blood) = row["fields"].get(&key) {
                        let intensity = u8::try_from(
                            blood["intensity"].as_u64().context("invalid blood mark")?,
                        )?;
                        map.mark_blood(at(pos)?, intensity);
                    }
                }
            }
            StartSite::Tower { pavement } => {
                for &p in pavement {
                    let position = at(p)?;
                    let mut cell = map.at(position).context("missing radio tower tile")?;
                    cell.terrain = data.terrain("t_pavement").context("missing pavement")?;
                    map.rebuild_tile(position, cell);
                }
            }
            StartSite::Guard(_) => unreachable!(),
        }
        for (position, name) in traps {
            let id = &data.trap(name).context("missing mission trap")?.id;
            map.initial_traps.retain(|t| t.position != position);
            map.initial_traps.push(TrapPlacement { position, id });
        }
        Ok(generated)
    }
}

impl World<'_> {
    /// The old guard representative already issued this chain at the
    /// shelter. Do not generate a second copy in the newly joined sector.
    pub(super) fn start_issuer_present(&self, template: &str) -> bool {
        let Some(site) = &self.map.assignment else {
            return false;
        };
        let Some(Goal::Assignment(task)) = self.mission_definition(&site.id).map(|q| &q.goal)
        else {
            return false;
        };
        matches!(task.extra, Some(StartSite::Guard(_)))
            && template == task.giver
            && self.npcs().any(|n| n.template == template)
    }

    pub(super) fn place_start_contact(&mut self, job: &str) -> Result<()> {
        let Some(Goal::Assignment(Assignment {
            extra: Some(StartSite::Guard(preferred)),
            ..
        })) = self.mission_definition(job).map(|q| &q.goal)
        else {
            return Ok(());
        };
        let section = self
            .map
            .floor_sections
            .iter()
            .find(|s| s.map == "evac_center_7")
            .context("missing hunter section")?;
        let preferred = section
            .translate(*preferred)
            .context("invalid hunter site")?;
        let at = (9..=15)
            .flat_map(|y| (9..=15).map(move |x| Point { x, y }))
            .filter_map(|p| section.translate(p))
            .filter(|&p| self.npc_square_free(p))
            .min_by_key(|&p| (super::distance(preferred, p), p.y, p.x))
            .context("blocked hunter site")?;
        self.spawn_npc(HUNTER, at)?;
        Ok(())
    }
}
