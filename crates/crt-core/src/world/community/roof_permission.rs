//! Dave gets the stair keys and his shelter only when he hears back from
//! the player. The merchant's agreement alone is still just field evidence.
use super::{
    site_tiles::Tile, worksites::Worksite, CommunityCatalog, FieldProgress, Goal, Objective, World,
};
use crate::{
    overmap::{RegionCoord, SiteSection, SECTOR_SIZE},
    world::settlement::Settlement,
    Catalog, Cell, Map, MapLibrary, Point,
};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const JOB: &str = "MISSION_BEGGAR_2_PERMISSION";
pub(super) const REPLY: &str = "TALK_REFUGEE_BEGGAR_2_PERMISSION";
pub(super) const APPROVAL: &str = "TALK_FREE_MERCHANTS_MERCHANT_DavePermission3";
pub(super) const NEXT: &str = "TALK_DINODAVE_1";
const HALL: &str = "evac_center_13";
const ROOF: &str = "evac_center_13_z1";
const AIR: &str = "evac_center_13_z2";
const UNLOCK: &str = "refcenter_unlock_roofstairs";
const HOME: &str = "cardboard_castle_1_main";
const COVER: &str = "cardboard_castle_1_roof";
const LOCKED: &str = "t_door_metal_locked";
const CLOSED: &str = "t_door_metal_c";

impl CommunityCatalog {
    pub fn with_roof_permission(
        mut self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
        seed: u64,
    ) -> Result<Self> {
        if selected != Some(JOB) {
            return Ok(self);
        }
        let rules = Arc::make_mut(&mut self.0);
        let job = rules
            .missions
            .get_mut(JOB)
            .context("missing roof permission")?;
        let end = job
            .site
            .permit_update
            .take()
            .context("missing permission effects")?;
        let approval = rules
            .roof_effects
            .get(APPROVAL)
            .context("missing merchant approval")?;
        let reply = rules
            .roof_effects
            .get(REPLY)
            .context("missing Dave's reply")?;
        ensure!(
            matches!(&job.goal, Goal::Assignment(task)
            if task.giver=="refugee_beggar2" && task.map=="evac_center_19"
                && matches!(&task.action, Objective::Dialogue{variable,contacts,required:1,item:None}
                    if variable=="Dave_Permission" && contacts==&["evac_merchant"]))
                && approval
                    == &json!({"u_add_var":"Dave_Permission","type":"mission","value":"yes"})
                && end
                    == json!([
                        {"u_adjust_var":"dave_castle_stage","adjustment":1},
                        {"u_adjust_var":"refugee_happiness","type":"counter","context":"refugee_center","adjustment":1},
                        {"mapgen_update":UNLOCK,"om_terrain":HALL}
                    ])
                && reply
                    == &json!([
                        {"finish_mission":JOB,"success":true},
                        {"npc_first_topic":NEXT},
                        {"mapgen_update":HOME,"om_terrain":ROOF,"z":1},
                        {"mapgen_update":COVER,"om_terrain":AIR,"z":2}
                    ]),
            "invalid rooftop permission"
        );
        let updates = &maps.mission_updates;
        ensure!(
            updates.get(UNLOCK)
                == Some(&json!({"translate_ter":[
                    {"from":LOCKED,"to":CLOSED,"x":1,"y":14},
                    {"from":LOCKED,"to":CLOSED,"x":21,"y":14}
                ]}))
                && updates.get(HOME)
                    == Some(&json!({
                        "translate_ter":[{"from":LOCKED,"to":CLOSED,"x":[0,23],"y":[0,23]}],
                        "place_nested":[{"chunks":[HOME],"x":0,"y":17}]
                    }))
                && updates.get(COVER)
                    == Some(&json!({"place_nested":[{"chunks":[COVER],"x":0,"y":16}]}))
                && data.terrain(CLOSED).is_some()
                && data.terrain(LOCKED).is_some(),
            "invalid rooftop work sites"
        );
        let top = data
            .site_catalog()?
            .build_floor(data, maps, "evac_center", 2, seed)?;
        ensure!(
            matches!(top.sections.as_slice(),[s] if s.map==AIR && s.turns==0)
                && (0..SECTOR_SIZE).all(|y| (0..SECTOR_SIZE).all(|x| top
                    .generated
                    .map
                    .at(Point { x, y })
                    .is_some_and(|c| c.terrain.id == "t_open_air" && c.furniture.is_none()))),
            "invalid overhead map"
        );
        ensure!(
            [APPROVAL, REPLY, NEXT]
                .iter()
                .all(|id| rules.greetings.contains_key(*id)),
            "missing rooftop dialogue"
        );
        job.site.report = Some(json!([approval, end, reply, updates]));
        for (z, map, tiles) in [
            (0, HALL, vec![]),
            (1, ROOF, furniture(maps.mission_chunk(HOME)?, data, 17)?),
            (2, AIR, furniture(maps.mission_chunk(COVER)?, data, 16)?),
        ] {
            job.site.worksites.push(Worksite {
                map: map.into(),
                region: RegionCoord::new(2, 0),
                z,
                order: z as u16,
                tiles,
            });
        }
        job.enable_chain_route();
        Ok(self)
    }

    pub(crate) fn permission_region(&self) -> Option<RegionCoord> {
        Some(self.missions().get(JOB)?.site.worksites.first()?.region)
    }
}

impl World<'_> {
    /// A successful report can trigger a speaker topic with its own
    /// response. Keep the ordinary mission success line for the journal.
    pub fn mission_report_line(&self, id: &str) -> Option<&str> {
        let data = &self.community.as_ref()?.data;
        if id == JOB && data.permission_region().is_some() {
            return data.0.greetings.get(REPLY).map(String::as_str);
        }
        Some(&self.mission_definition(id)?.success)
    }

    /// Validate the last report against the same contact that granted
    /// permission. A bystander or a previous campaign has no such reply.
    pub fn roof_approval_message(&self, merchant: u32) -> Option<&str> {
        let data = &self.community.as_ref()?.data;
        data.permission_region()?;
        let giver = self
            .npcs()
            .find(|n| n.quest.as_ref().is_some_and(|q| q.id == JOB))?;
        let FieldProgress::Dialogue { agreed, .. } = self.field_progress(giver.id)? else {
            return None;
        };
        if !agreed.contains(&merchant) {
            return None;
        }
        data.0.greetings.get(APPROVAL).map(String::as_str)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chunk {
    mapgensize: [u16; 2],
    rows: [String; 6],
    furniture: BTreeMap<char, String>,
}

fn furniture(source: &Value, data: &Catalog, offset: u16) -> Result<Vec<Tile>> {
    let chunk = Chunk::deserialize(source)?;
    ensure!(chunk.mapgensize == [6, 6], "invalid cardboard shelter size");
    let mut tiles = Vec::with_capacity(36);
    for (y, row) in chunk.rows.iter().enumerate() {
        ensure!(row.chars().count() == 6, "invalid cardboard shelter row");
        for (x, symbol) in row.chars().enumerate() {
            let id = chunk
                .furniture
                .get(&symbol)
                .context("unknown shelter symbol")?;
            ensure!(
                data.furniture(id).is_some() && (offset != 16 || id == "f_cardboard_roof"),
                "invalid cardboard shelter furniture"
            );
            tiles.push(Tile {
                at: Point {
                    x: x as u16,
                    y: offset + y as u16,
                },
                terrain: None,
                furniture: Some(id.clone()),
            });
        }
    }
    Ok(tiles)
}

impl Worksite {
    pub(super) fn support_level(&self) -> i8 {
        if self.map == AIR {
            1
        } else {
            self.z
        }
    }

    pub(super) fn support_section(&self) -> &str {
        if self.map == AIR {
            ROOF
        } else {
            &self.map
        }
    }

    pub(super) fn paint(
        &self,
        map: &mut Map<'_>,
        section: &SiteSection,
        mut work: Option<(&str, &mut Settlement)>,
    ) -> Result<()> {
        if matches!(self.map.as_str(), HALL | ROOF) {
            // BN translate_ter uses the full OMT even when the placement
            // supplies an x and y. Do not recreate an already smashed door.
            let closed = map
                .catalog()
                .terrain(CLOSED)
                .context("missing metal door")?;
            for y in 0..SECTOR_SIZE {
                for x in 0..SECTOR_SIZE {
                    let at = section
                        .translate(Point { x, y })
                        .context("invalid stair section")?;
                    if let Some((zone, site)) = &mut work {
                        site.translate_base_lock(zone, map, at)?;
                    }
                    let mut tile = map.at(at).context("missing stair section")?;
                    if tile.terrain.id == LOCKED {
                        tile.terrain = closed;
                        map.rebuild_tile(at, tile);
                    }
                }
            }
        }
        for tile in &self.tiles {
            if self.map == AIR {
                // The z+2 sector is all open air. Its roof shades z+1
                // without adding a walkable floor or an invented staircase.
                let at = tile.position(section)?;
                let data = map.catalog();
                let id = tile.furniture.as_deref().context("empty canopy")?;
                map.overhead.insert(
                    (at.x, at.y),
                    Cell {
                        terrain: data.terrain("t_open_air").context("missing open air")?,
                        furniture: Some(data.furniture(id).context("missing cardboard roof")?),
                    },
                );
            } else {
                tile.apply(
                    map,
                    section,
                    work.as_mut().map(|(zone, site)| (*zone, &mut **site)),
                )?;
            }
        }
        Ok(())
    }
}
