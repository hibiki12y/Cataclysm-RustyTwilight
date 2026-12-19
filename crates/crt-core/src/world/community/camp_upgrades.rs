//! The broker's deliveries change the same BN camp. Replay
//! completed work before door changes and player construction on reload.
use super::{site_tiles, CommunityCatalog, Goal, MissionDefinition, State, World};
use crate::{overmap::RegionCoord, Catalog, MapLibrary};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};

pub(super) const JOBS: [&str; 6] = [
    "MISSION_BUILD_CAMP_1",
    "MISSION_BUILD_CAMP_2",
    "MISSION_BUILD_CAMP_3",
    "MISSION_BUILD_CAMP_4",
    "MISSION_BUILD_CAMP_5",
    "MISSION_BUILD_CAMP_6",
];
const CAMP: &str = "homelesscamp";

fn valid_supplies(i: usize, goal: &Goal, data: &Catalog) -> bool {
    let (items, count): (&[&str], u32) = match i {
        0 => (&["2x4"], 100),
        1 => (&["2x4"], 150),
        2 => (
            &["rope_6", "rope_30", "rope_makeshift_6", "rope_makeshift_30"],
            6,
        ),
        3 => (&["saw", "bow_saw", "misc_repairkit"], 1),
        4 => (&["shovel"], 1),
        _ => (&["char_smoker"], 1),
    };
    let goals = match goal {
        Goal::Any(goals) => goals.as_slice(),
        _ => std::slice::from_ref(goal),
    };
    // BN still names bow_saw in the dialogue condition, although the
    // stock catalog only defines saw and misc_repairkit. A disjunction
    // needs one available choice, while its original checklist stays intact.
    goals.len() == items.len()
        && items.iter().any(|name| data.item_kind(name).is_some())
        && items.iter().all(|&name| {
            goals
                .iter()
                .any(|g| matches!(g, Goal::Item { item, count:n } if item == name && *n == count))
        })
}

impl CommunityCatalog {
    /// Keep the raw report and resolved tiles in the route fingerprint.
    /// A direct start at the smoker never implies a prior shovel delivery.
    pub fn with_camp_upgrades(
        mut self,
        selected: Option<&str>,
        data: &Catalog,
        maps: &MapLibrary,
    ) -> Result<Self> {
        let Some(selected) = selected else {
            return Ok(self);
        };
        let (first, fields) = match selected {
            "MISSION_KILL_SLIMES" => (0, 2),
            "MISSION_HUNT_ANTS" => (0, 1),
            _ => {
                let Some(index) = JOBS.iter().position(|&id| id == selected) else {
                    return Ok(self);
                };
                (index, 0)
            }
        };
        let rules = Arc::make_mut(&mut self.0);
        // Keep the two existing hunting grounds in front of the camp.
        for (id, next) in [
            ("MISSION_KILL_SLIMES", "MISSION_HUNT_ANTS"),
            ("MISSION_HUNT_ANTS", JOBS[0]),
        ]
        .into_iter()
        .skip(2 - fields)
        {
            let hunt = rules.missions.get(id).context("missing camp hunt")?;
            ensure!(
                hunt.followup.as_deref() == Some(next) && hunt.route_maps() == ["field"],
                "invalid camp approach"
            );
        }
        for (i, &id) in JOBS.iter().enumerate().skip(first) {
            let job = rules.missions.get_mut(id).context("missing camp mission")?;
            ensure!(
                job.followup.as_deref() == JOBS.get(i + 1).copied()
                    && job.site.maps.is_empty()
                    && valid_supplies(i, &job.goal, data),
                "invalid camp assignment"
            );
            job.enable_chain_route();
            if i == first {
                job.site.maps.push(CAMP.into());
            }
            if i == 3 {
                // The saw delivery has no mapgen effect.
                ensure!(
                    job.site
                        .camp_update
                        .as_ref()
                        .is_some_and(serde_json::Value::is_null),
                    "unexpected saw update"
                );
                continue;
            }
            let chunk = format!("homeless_camp_refurb_{}", if i < 3 { i + 1 } else { i });
            let update = job.site.camp_update.take().context("missing camp update")?;
            ensure!(
                update
                    == json!({"om_terrain": CAMP,
                "place_nested": [{"chunks": [chunk], "x": 0, "y": 0}]}),
                "invalid camp placement"
            );
            job.site.report = Some(update);
            job.site.camp_region = Some(RegionCoord::new(1 + fields as i32, 0));
            job.site.camp = site_tiles::read_chunk(maps.mission_chunk(&chunk)?, data)?;
        }
        Ok(self)
    }
}

impl World<'_> {
    pub(super) fn install_camp_upgrade(&mut self, job: &MissionDefinition) -> Result<()> {
        if job.site.camp.is_empty() {
            return Ok(());
        }
        let zone = job
            .site
            .camp_region
            .context("missing camp destination")?
            .zone_id();
        let Some(map) = self.zone_map(&zone) else {
            // The survivor can report before first entering the camp.
            return Ok(());
        };
        let section = site_tiles::section(map, CAMP).context("wrong camp footprint")?;
        let parked = self.zones.parked.get(&zone);
        let (player, monsters) = parked.map_or((self.player, self.monsters()), |z| {
            (z.player, z.monsters.as_slice())
        });
        for tile in &job.site.camp {
            let at = tile.position(&section)?;
            ensure!(
                player != at
                    && self.npc_in_zone(&zone, at).is_none()
                    && self.vehicle_in_zone(&zone, at).is_none()
                    && !monsters.iter().any(|m| m.position == at),
                "occupied camp work site"
            );
        }
        let target = match self.zones.parked.get_mut(&zone) {
            Some(area) => &mut Arc::make_mut(area).map,
            None => &mut self.map,
        };
        for tile in &job.site.camp {
            tile.apply(
                target,
                &section,
                self.settlement.as_mut().map(|s| (zone.as_str(), s)),
            )?;
        }
        Ok(())
    }

    pub(super) fn populate_camp_upgrades(&mut self) -> Result<()> {
        if self.map.section.as_ref().is_some_and(|s| s.map == CAMP) {
            for id in JOBS {
                if self.npcs().any(|n| n.completed.contains(id)) {
                    if let Some(job) = self
                        .mission_definition(id)
                        .filter(|job| {
                            job.site
                                .camp_region
                                .is_some_and(|at| at.zone_id() == self.active_zone())
                        })
                        .cloned()
                    {
                        self.install_camp_upgrade(&job)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub(in crate::world) fn restore_camp_upgrades(
        &self,
        state: Option<&State>,
        zones: &mut BTreeMap<&str, Self>,
    ) -> Result<()> {
        for id in JOBS {
            let Some(job) = self.mission_definition(id) else {
                continue;
            };
            let Some(at) = job.site.camp_region else {
                continue;
            };
            if state.is_some_and(|s| s.npcs.iter().any(|n| n.completed.contains(id))) {
                if let Some(floor) = zones.get_mut(at.zone_id().as_str()) {
                    let section =
                        site_tiles::section(&floor.map, CAMP).context("wrong camp footprint")?;
                    for tile in &job.site.camp {
                        tile.apply(&mut floor.map, &section, None)?;
                    }
                }
            }
        }
        Ok(())
    }
}
