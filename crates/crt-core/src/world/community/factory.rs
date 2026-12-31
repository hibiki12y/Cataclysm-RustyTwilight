//! The intercom's map updates apply once to every visited Hub surface.
//! Regenerate permanent terrain before validating doors on a resumed map.
use super::{MissionDefinition, State, World};
use crate::{Catalog, Cell, Map, MapLibrary, Point, SpawnKind, TrapPlacement};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

const CAMP: &str = "robofachq_surface_b0";
const ENTRY: &str = "robofachq_surface_entrance";
const CONVOY: &str = super::convoy::JOB;
const LIGHT: &str = "MISSION_ROBOFAC_INTERCOM_3";
const UPDATES: &[&str] = &[CONVOY, LIGHT];

#[derive(Clone, Debug, Serialize)]
pub(super) struct Change {
    sector: String,
    tiles: Vec<Tile>,
    traps: Vec<(Point, String)>,
    stock: Vec<(Point, String, u32)>,
    staff: Vec<(Point, String)>,
}
#[derive(Clone, Debug, Serialize)]
struct Tile {
    at: Point,
    terrain: Option<String>,
    furniture: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MerchantCamp {
    pub zone: String,
    pub residents: Vec<u32>,
    pub stock_piles: usize,
}

fn coord(v: &Value) -> Result<Point> {
    Ok(Point {
        x: serde_json::from_value(v["x"].clone())?,
        y: serde_json::from_value(v["y"].clone())?,
    })
}

impl MissionDefinition {
    /// Read the permanent door and elevator changes from the intercom's
    /// actual completion record. Do not apply an earlier camp reward here.
    pub(super) fn prepare_photonics(&mut self, data: &Catalog) -> Result<()> {
        let end = self
            .site
            .factory_end
            .clone()
            .context("missing photonics report")?;
        let rows = end["update_mapgen"]
            .as_array()
            .context("missing entrance changes")?;
        let [row] = rows.as_slice() else {
            anyhow::bail!("ambiguous entrance changes")
        };
        ensure!(row["om_terrain"] == ENTRY, "unexpected factory entrance");
        let mut update = Change {
            sector: ENTRY.into(),
            tiles: vec![],
            traps: vec![],
            stock: vec![],
            staff: vec![],
        };
        let edits = row["set"].as_array().context("missing entrance tiles")?;
        let mut expected = BTreeMap::from([
            ((16, 15), "t_door_metal_c"),
            ((17, 15), "t_door_metal_c"),
            ((14, 19), "t_elevator_control"),
            ((14, 22), "t_elevator_control"),
        ]);
        for edit in edits {
            let at = coord(edit)?;
            let id = edit["id"].as_str().context("missing entrance terrain")?;
            ensure!(
                edit["point"] == "terrain"
                    && expected.remove(&(at.x, at.y)) == Some(id)
                    && data.terrain(id).is_some(),
                "invalid entrance terrain"
            );
            update.tiles.push(Tile {
                at,
                terrain: Some(id.into()),
                furniture: None,
            });
        }
        ensure!(expected.is_empty(), "incomplete factory entrance");
        self.site.hub.push(update);
        self.site.report = Some(end);
        Ok(())
    }

    pub(super) fn prepare_camp(
        &mut self,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<()> {
        let updates = self
            .site
            .factory_end
            .as_ref()
            .and_then(|e| e["update_mapgen"].as_array())
            .context("missing factory reports")?;
        ensure!(updates.len() == 2, "expected two factory reports");
        for row in updates {
            let name = row["om_terrain"]
                .as_str()
                .context("missing factory sector")?;
            let nests = row["place_nested"]
                .as_array()
                .context("missing factory placement")?;
            let [nest] = nests.as_slice() else {
                anyhow::bail!("ambiguous factory update")
            };
            let id = nest["chunks"][0]
                .as_str()
                .context("missing factory chunk")?;
            ensure!(
                matches!(
                    (name, id),
                    (CAMP, "robofac_hq_surface_freemerchant_camp")
                        | (ENTRY, "robofac_hq_surface_merc_1")
                ) && !self.site.hub.iter().any(|u| u.sector == name),
                "unexpected factory update"
            );
            let chunk = maps.mission_chunk(id)?;
            let origin = coord(nest)?;
            // Use the normal nested projection for traps, item groups and
            // repeat chances. Only painted symbols replace existing ground.
            let generated = maps.factory_layer(data, nests, seed)?;
            let mut update = Change {
                sector: name.into(),
                tiles: Vec::new(),
                stock: Vec::new(),
                staff: Vec::new(),
                traps: Vec::new(),
            };
            for (y, line) in chunk["rows"]
                .as_array()
                .context("missing factory rows")?
                .iter()
                .enumerate()
            {
                for (x, sym) in line
                    .as_str()
                    .context("invalid camp row")?
                    .chars()
                    .enumerate()
                {
                    let sym = sym.to_string();
                    let at = Point {
                        x: origin
                            .x
                            .checked_add(x.try_into()?)
                            .context("invalid camp width")?,
                        y: origin
                            .y
                            .checked_add(y.try_into()?)
                            .context("invalid camp height")?,
                    };
                    let cell = generated
                        .map
                        .at(at)
                        .context("factory stamp outside section")?;
                    let terrain = chunk["terrain"].get(&sym).map(|_| cell.terrain.id.clone());
                    let furniture = cell.furniture.map(|f| f.id.clone());
                    if terrain.is_some() || furniture.is_some() {
                        update.tiles.push(Tile {
                            at,
                            terrain,
                            furniture,
                        });
                    }
                }
            }
            for t in generated.map.initial_traps() {
                update.traps.push((t.position, t.id.into()));
            }
            for s in generated.spawns {
                ensure!(s.kind == SpawnKind::Item, "unexpected factory occupant");
                update.stock.push((s.position, s.id, s.count));
            }
            for resident in chunk["place_npcs"]
                .as_array()
                .context("missing factory personnel")?
            {
                let square = coord(resident)?;
                let at = Point {
                    x: origin
                        .x
                        .checked_add(square.x)
                        .context("invalid resident x")?,
                    y: origin
                        .y
                        .checked_add(square.y)
                        .context("invalid resident y")?,
                };
                ensure!(at.x < 24 && at.y < 24, "resident outside sector");
                update.staff.push((
                    at,
                    resident["class"]
                        .as_str()
                        .context("invalid resident type")?
                        .into(),
                ));
            }
            ensure!(
                update.staff.len() == if name == CAMP { 3 } else { 1 },
                "missing factory staff"
            );
            self.site.hub.push(update);
        }
        Ok(())
    }
}

fn on_surface(map: &Map<'_>) -> bool {
    map.floor_sections.iter().any(|s| s.map == ENTRY)
}

impl Change {
    fn locate(&self, map: &Map<'_>, at: Point) -> Result<Point> {
        map.floor_sections
            .iter()
            .find(|s| s.map == self.sector)
            .and_then(|s| s.translate(at))
            .context("unknown factory position")
    }
    fn apply(&self, map: &mut Map<'_>) -> Result<()> {
        let data = map.catalog();
        for edit in &self.tiles {
            let at = self.locate(map, edit.at)?;
            let cell = map.at(at).context("missing factory square")?;
            let terrain = match &edit.terrain {
                Some(id) => data.terrain(id).context("unknown factory terrain")?,
                None => cell.terrain,
            };
            let furniture = edit
                .furniture
                .as_ref()
                .map(|id| data.furniture(id).context("unknown camp furniture"))
                .transpose()?;
            map.rebuild_tile(at, Cell { terrain, furniture });
        }
        for (local, id) in &self.traps {
            let position = self.locate(map, *local)?;
            let id = &data.trap(id).context("unknown factory fixture")?.id;
            map.initial_traps.retain(|t| t.position != position);
            map.initial_traps.push(TrapPlacement { position, id });
        }
        Ok(())
    }
}

fn finished(state: &State, job: &str) -> bool {
    state.npcs.iter().any(|n| n.completed.contains(job))
}

impl super::CommunityCatalog {
    pub(crate) fn hub_elevator(&self) -> bool {
        self.missions()
            .get(LIGHT)
            .is_some_and(|m| m.site.hub_elevator)
    }
}

impl State {
    /// The BN elevator hook reads the player's dialogue variable. Having
    /// the template or an accepted job does not establish clearance.
    fn hub_clearance(&self) -> bool {
        finished(self, LIGHT)
            && self
                .events
                .as_ref()
                .and_then(|e| {
                    e.variables
                        .player
                        .get("npctalk_var_dialogue_intercom_completed_robofac_intercom_3")
                })
                .is_some_and(|v| v == "yes")
    }

    pub(super) fn initial_faction<'a>(
        &self,
        template: &'a super::NpcTemplate,
        map: &Map<'_>,
    ) -> &'a str {
        if template.faction == "robofac"
            && template.chat == "TALK_HUB_SECURITY"
            && map.hub_stop().is_some_and(|i| i > 0)
            && self.hub_clearance()
        {
            "robofac_auxiliaries"
        } else {
            &template.faction
        }
    }
}

impl<'a> World<'a> {
    /// Only clearance-gated underground blueprints get the authorized
    /// turret faction. Normal mapgen and unrelated turrets stay unchanged.
    pub(crate) fn authorize_hub_turrets(&mut self) {
        for actor in &mut self.zombies {
            actor.hub_turret = actor.kind.id() == "mon_robofac_turret_light";
        }
    }

    pub(crate) fn hub_clearance(&self) -> bool {
        self.community
            .as_ref()
            .is_some_and(|c| c.data.hub_elevator() && c.state.hub_clearance())
    }

    pub fn factory_camp(&self) -> Option<&MerchantCamp> {
        self.community.as_ref()?.state.factory.as_ref()
    }

    pub(super) fn install_factory(&mut self, task: &MissionDefinition) -> Result<()> {
        if task.site.hub.is_empty() {
            return Ok(());
        }
        let mut touched = Vec::new();
        if on_surface(&self.map) {
            for edit in &task.site.hub {
                edit.apply(&mut self.map)?;
            }
            touched.push(self.active_zone().to_owned());
        }
        for (id, zone) in &mut self.zones.parked {
            if on_surface(&zone.map) {
                for edit in &task.site.hub {
                    edit.apply(&mut Arc::make_mut(zone).map)?;
                }
                touched.push(id.clone());
            }
        }
        for id in touched {
            self.update_factory_traps(&id);
        }
        Ok(())
    }

    pub(in crate::world) fn restore_factory(
        &self,
        state: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<()> {
        if zones
            .values()
            .any(|w| w.map.native.is_none() && w.map.hub_stop().is_some_and(|i| i > 0))
        {
            ensure!(
                self.community
                    .as_ref()
                    .is_some_and(|c| c.data.hub_elevator())
                    && state.is_some_and(State::hub_clearance),
                "unauthorized Hub floor"
            );
        }
        let Some(state) = state else { return Ok(()) };
        for &job in UPDATES {
            if let Some(task) = self
                .mission_definition(job)
                .filter(|d| !d.site.hub.is_empty() && finished(state, job))
            {
                for floor in zones.values_mut().filter(|f| on_surface(&f.map)) {
                    for edit in &task.site.hub {
                        edit.apply(&mut floor.map)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// The actual stock and people are registered on the first arrival
    /// after the report. Returning again never replaces traded goods or NPCs.
    pub(super) fn populate_factory(
        &mut self,
        ids: &mut Vec<u32>,
        seed: u64,
        first: bool,
    ) -> Result<()> {
        if !on_surface(&self.map) {
            return Ok(());
        }
        let zone = self.active_zone().to_owned();
        for &job in UPDATES {
            let Some(task) = self.mission_definition(job).filter(|d| {
                !d.site.hub.is_empty()
                    && finished(&self.community.as_ref().expect("community").state, job)
            }) else {
                continue;
            };
            let edits = task.site.hub.clone();
            if first {
                for edit in &edits {
                    edit.apply(&mut self.map)?;
                }
                self.update_factory_traps(&zone);
            }
            if job != CONVOY || self.factory_camp().is_some() {
                continue;
            }
            let mut camp = MerchantCamp {
                zone: zone.clone(),
                residents: vec![],
                stock_piles: 0,
            };
            for edit in &edits {
                for (local, item, count) in &edit.stock {
                    let at = edit.locate(&self.map, *local)?;
                    self.place_item_by_id(at, item, *count)?;
                    camp.stock_piles += 1;
                }
                for (local, name) in &edit.staff {
                    let at = edit.locate(&self.map, *local)?;
                    let at = self
                        .near_free(at, 2)
                        .context("no free factory resident square")?;
                    let id = self.spawn_npc_seeded(name, at, seed)?;
                    camp.residents.push(id);
                    ids.push(id);
                }
            }
            self.community.as_mut().expect("community").state.factory = Some(camp);
        }
        Ok(())
    }
    pub(super) fn validate_factory(&self, state: &State) -> Result<()> {
        let task = self
            .mission_definition(CONVOY)
            .filter(|d| !d.site.hub.is_empty() && finished(state, CONVOY));
        let Some(camp) = &state.factory else {
            ensure!(
                task.is_none() || !on_surface(&self.map),
                "missing installed factory camp"
            );
            return Ok(());
        };
        let task = task.context("unearned factory camp")?;
        let staff = task
            .site
            .hub
            .iter()
            .flat_map(|u| &u.staff)
            .collect::<Vec<_>>();
        ensure!(
            state.populated.contains(&camp.zone)
                && self.zone_map(&camp.zone).is_some_and(on_surface)
                && camp.stock_piles == task.site.hub.iter().map(|u| u.stock.len()).sum::<usize>()
                && camp.residents.len() == staff.len()
                && camp.residents.windows(2).all(|w| w[0] < w[1])
                && camp.residents.iter().zip(staff).all(|(id, (_, name))| state
                    .npcs
                    .iter()
                    .any(|n| n.id == *id && &n.template == name)),
            "invalid factory camp"
        );
        Ok(())
    }
}
