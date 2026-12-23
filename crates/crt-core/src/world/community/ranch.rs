//! A prospectus belongs to one accepted merchant job. Re-entering the
//! ranch keeps the same staff, including casualties and recruited NPCs.
mod winch;
pub use winch::WinchResult;

use super::{Encounter, Gift, MissionDefinition, NpcReport, QuestStatus, State, World};
use crate::{Catalog, Cell, Map, Point};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

pub(super) const JOB: &str = "MISSION_FREE_MERCHANTS_EVAC_3";
pub(super) const FOREMAN_TRAIT: &str = "NPC_MISSION_LEV_1";
const SITE: &str = "ranch_camp_67";
const GARAGE: &str = "evac_center_8";
const FOREMAN: &str = "ranch_foreman";
const WORKER: &str = "ranch_construction_1";
pub(super) const ITEM: &str = "commune_prospectus";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ranch {
    pub zone: String,
    pub foreman: u32,
    pub worker: u32,
    pub issued: Option<u64>,
    pub issued_at: Option<u64>,
}

impl MissionDefinition {
    /// Validate the two local gate control placements in the report update.
    pub(super) fn ranch_gates(&self, data: &Catalog) -> Result<Vec<Point>> {
        let update = self.site.report.as_ref().context("missing garage update")?;
        ensure!(
            update["om_terrain"] == GARAGE && data.terrain("t_gates_mech_control_lab").is_some(),
            "missing garage controls"
        );
        let mut points = Vec::new();
        for tile in update["set"].as_array().context("missing gate tiles")? {
            ensure!(
                tile["point"] == "terrain" && tile["id"] == "t_gates_mech_control_lab",
                "unexpected garage tile"
            );
            let p = Point {
                x: serde_json::from_value(tile["x"].clone())?,
                y: serde_json::from_value(tile["y"].clone())?,
            };
            ensure!(
                p.x < 24 && p.y < 24 && !points.contains(&p),
                "invalid garage control position"
            );
            points.push(p);
        }
        ensure!(points.len() == 2, "expected two garage controls");
        Ok(points)
    }
}

fn garage_section(map: &Map<'_>) -> Option<crate::overmap::SiteSection> {
    super::site_tiles::section(map, GARAGE)
}
fn garage(map: &Map<'_>) -> bool {
    garage_section(map).is_some()
}
fn repair(map: &mut Map<'_>, points: &[Point]) -> Result<()> {
    if !garage(map) {
        return Ok(());
    }
    let terrain = map
        .catalog()
        .terrain("t_gates_mech_control_lab")
        .context("missing gate control")?;
    for &local in points {
        let p = garage_section(map)
            .and_then(|s| s.translate(local))
            .context("invalid garage coordinates")?;
        ensure!(map.at(p).is_some(), "invalid garage placement");
        map.rebuild_tile(
            p,
            Cell {
                terrain,
                furniture: None,
            },
        );
    }
    Ok(())
}
fn completed(state: &State) -> bool {
    state.npcs.iter().any(|n| n.completed.contains(JOB))
}

impl<'a> World<'a> {
    pub fn ranch(&self) -> Option<&Ranch> {
        self.community.as_ref()?.state.ranch.as_ref()
    }
    fn ranch_active(&self) -> bool {
        self.npcs().any(|n| {
            n.quests()
                .any(|q| q.id == JOB && q.status == QuestStatus::Active)
        })
    }
    pub fn prospectus_contact(&self, id: u32) -> bool {
        self.ranch()
            .is_some_and(|r| r.foreman == id && r.issued.is_none())
            && self.ranch_active()
            && self.can_talk(id).is_ok()
    }
    pub(super) fn issue_prospectus(&mut self, report: &mut NpcReport) -> Result<()> {
        self.pay_gifts(
            &[Gift {
                item: ITEM.into(),
                count: 1,
                container: None,
            }],
            report,
        )?;
        let r = self
            .community
            .as_mut()
            .expect("enabled")
            .state
            .ranch
            .as_mut()
            .expect("foreman");
        r.issued = Some(*report.received.first().context("missing prospectus")?);
        r.issued_at = Some(self.elapsed_moves);
        Ok(())
    }

    pub(super) fn populate_ranch(&mut self, ids: &mut Vec<u32>) -> Result<()> {
        let Some(task) = self
            .mission_definition(JOB)
            .filter(|d| d.encounter() == Some(Encounter::Ranch))
        else {
            return Ok(());
        };
        if garage(&self.map) && completed(&self.community.as_ref().expect("enabled").state) {
            let gates = task.ranch_gates(self.map.catalog())?;
            return repair(&mut self.map, &gates);
        }
        let Some(section) = super::site_tiles::section(&self.map, SITE) else {
            return Ok(());
        };
        if self.ranch().is_some() || !self.ranch_active() {
            return Ok(());
        }
        let placements = task
            .route_updates()
            .iter()
            .flat_map(|u| u["place_npcs"].as_array().into_iter().flatten())
            .collect::<Vec<_>>();
        let placement = |name: &str| -> Result<Point> {
            let row = placements
                .iter()
                .find(|row| row["class"] == name)
                .context("missing ranch resident")?;
            ensure!(
                name != FOREMAN || (row["target"] == true && row["add_trait"] == FOREMAN_TRAIT),
                "invalid ranch foreman"
            );
            section
                .translate(Point {
                    x: serde_json::from_value(row["x"].clone())?,
                    y: serde_json::from_value(row["y"].clone())?,
                })
                .context("invalid ranch position")
        };
        let anchors = [placement(FOREMAN)?, placement(WORKER)?];
        let mut spawn = |name: &str, p: Point| -> Result<u32> {
            let at = self.near_free(p, 2).context("blocked ranch contact")?;
            let id = self.spawn_npc(name, at)?;
            ids.push(id);
            Ok(id)
        };
        let foreman = spawn(FOREMAN, anchors[0])?;
        let worker = spawn(WORKER, anchors[1])?;
        let zone = self.active_zone().to_owned();
        let community = self.community.as_mut().expect("enabled");
        if let Some(events) = &mut community.state.events {
            events.place_foreman(&community.data, foreman)?;
        }
        community.state.ranch = Some(Ranch {
            zone,
            foreman,
            worker,
            issued: None,
            issued_at: None,
        });
        Ok(())
    }

    pub(super) fn install_ranch_gates(&mut self, task: &MissionDefinition) -> Result<()> {
        let gates = task.ranch_gates(self.map.catalog())?;
        repair(&mut self.map, &gates)?;
        for z in self.zones.parked.values_mut().filter(|z| garage(&z.map)) {
            repair(&mut Arc::make_mut(z).map, &gates)?;
        }
        Ok(())
    }

    pub(in crate::world) fn restore_ranch_gates(
        &self,
        state: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<()> {
        let Some(task) = self
            .mission_definition(JOB)
            .filter(|d| d.encounter() == Some(Encounter::Ranch) && state.is_some_and(completed))
        else {
            return Ok(());
        };
        let gates = task.ranch_gates(self.map.catalog())?;
        for zone in zones.values_mut() {
            repair(&mut zone.map, &gates)?
        }
        Ok(())
    }

    pub(super) fn validate_ranch(&self, state: &State) -> Result<()> {
        let selected =
            self.mission_definition(JOB).and_then(|d| d.encounter()) == Some(Encounter::Ranch);
        let Some(r) = &state.ranch else {
            ensure!(
                !selected
                    || !state.populated.iter().any(|z| self
                        .zone_map(z)
                        .is_some_and(|m| super::site_tiles::section(m, SITE).is_some())),
                "missing ranch staff"
            );
            return Ok(());
        };
        let resident = |id, name| state.npcs.iter().any(|n| n.id == id && n.template == name);
        ensure!(
            selected
                && state.populated.contains(&r.zone)
                && self
                    .zone_map(&r.zone)
                    .is_some_and(|m| super::site_tiles::section(m, SITE).is_some())
                && resident(r.foreman, FOREMAN)
                && resident(r.worker, WORKER)
                && (completed(state)
                    || state
                        .npcs
                        .iter()
                        .flat_map(|n| n.quests())
                        .any(|q| q.id == JOB
                            && q.accepted_at
                                .is_some_and(|t| r.issued_at.map_or(true, |at| t <= at)))),
            "invalid ranch staff"
        );
        ensure!(
            r.issued.is_some() == r.issued_at.is_some()
                && r.issued_at
                    .map_or(true, |at| at >= self.civilian_arrival(&r.zone)
                        && at < self.elapsed_moves)
                && r.issued.map_or(true, |id| id > 0
                    && id <= self.items.last_id
                    && self
                        .instance(id)
                        .map_or(true, |it| self.item_id(it.kind) == ITEM)),
            "invalid prospectus issue"
        );
        Ok(())
    }
}
