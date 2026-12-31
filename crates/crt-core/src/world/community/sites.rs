//! A BN scenario can assign a mission with no NPC. Its progress belongs
//! to the player even when the shelter resident dies or leaves the party.
use super::{
    data::effects, objectives::reached, Assignment, FieldProgress, Goal, MissionDefinition,
    Objective, QuestEvidence, State, World,
};
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize)]
pub(super) struct SitePlan {
    pub scenario: bool,
    #[serde(skip)]
    game_start: bool,
    /// Overmap placement is only needed when drawing a new scenario.
    #[serde(skip)]
    target: Option<Value>,
    pub maps: Vec<String>,
    pub updates: Vec<Value>,
    placement: Option<Placement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encounter: Option<Encounter>,
    #[serde(skip_serializing_if = "Option::is_none")]
    route: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) report: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) negotiation: Option<super::supply::Terms>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub expedition: bool,
    #[serde(skip)]
    pub(super) factory_end: Option<Value>,
    #[serde(skip)]
    pub(super) bay_update: Option<Value>,
    #[serde(skip)]
    pub(super) camp_update: Option<Value>,
    #[serde(skip)]
    pub(super) farm_update: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) cabin: Option<super::farm::Cabin>,
    #[serde(skip)]
    pub(super) mill_update: Option<Value>,
    #[serde(skip)]
    pub(super) solar_update: Option<Value>,
    #[serde(skip)]
    pub(super) permit_update: Option<Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) camp: Vec<super::site_tiles::Tile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) mines: Vec<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) camp_region: Option<crate::overmap::RegionCoord>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) worksites: Vec<super::worksites::Worksite>,
    #[serde(skip)]
    pub(super) ranch_update: Option<Value>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) ranch_works: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) whole_ranch: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) land: Vec<super::land::Claim>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) ranch_arrivals: Vec<super::ranch_works::Arrival>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) factory: Option<super::convoy::FactoryPlan>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) hub: Vec<super::factory::Change>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(super) hub_elevator: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) writ: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) dialogue: Option<super::supply::DialogueModifiers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rooms: Option<bool>,
}

#[derive(Clone, Copy, Debug, Serialize)]
enum Placement {
    Diary,
    DepositBox,
}

impl SitePlan {
    pub(super) fn read(row: &Value) -> Self {
        let start = &row["start"];
        let maps = effects(&start["reveal_om_ter"])
            .chain([&start["assign_mission_target"]["om_terrain"]])
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let placement = match (start.as_str(), row["item"].as_str()) {
            (Some("place_priest_diary"), Some("priest_diary")) => Some(Placement::Diary),
            (Some("place_deposit_box"), Some("safe_box")) if row["end"] == "deposit_box" => {
                Some(Placement::DepositBox)
            }
            _ => None,
        };
        Self {
            placement,
            target: start.get("assign_mission_target").cloned(),
            encounter: None,
            route: None,
            negotiation: None,
            factory: None,
            hub: vec![],
            hub_elevator: false,
            writ: None,
            factory_end: matches!(
                row["id"].as_str(),
                Some("MISSION_ROBOFAC_INTERCOM_2" | "MISSION_ROBOFAC_INTERCOM_3")
            )
            .then(|| row["end"].clone()),
            bay_update: (row["id"] == super::back_bay::JOB)
                .then(|| row["end"]["update_mapgen"].clone()),
            camp_update: row["id"]
                .as_str()
                .filter(|id| super::camp_upgrades::JOBS.contains(id))
                .map(|_| row["end"]["update_mapgen"].clone()),
            mill_update: matches!(
                row["id"].as_str(),
                Some(super::lumbermill::NAILS | super::lumbermill::BLANKETS)
            )
            .then(|| row["end"]["update_mapgen"].clone()),
            solar_update: (row["id"] == super::solar_array::JOB)
                .then(|| row["end"]["update_mapgen"].clone()),
            permit_update: (row["id"] == super::roof_permission::JOB)
                .then(|| row["end"]["effect"].clone()),
            camp: vec![],
            mines: vec![],
            farm_update: super::farm::update(row),
            cabin: None,
            camp_region: None,
            worksites: vec![],
            ranch_update: row["id"]
                .as_str()
                .and_then(super::ranch_works::stage)
                .map(|_| row["end"]["update_mapgen"].clone()),
            ranch_works: false,
            whole_ranch: false,
            land: vec![],
            ranch_arrivals: vec![],
            dialogue: None,
            report: (row["id"] == "MISSION_FREE_MERCHANTS_EVAC_3")
                .then(|| row["end"]["update_mapgen"].clone()),
            expedition: false,
            rooms: None,
            scenario: effects(&row["origins"])
                .any(|v| v == "ORIGIN_GAME_START" || v == "ORIGIN_COMPUTER"),
            game_start: effects(&row["origins"]).any(|v| v == "ORIGIN_GAME_START"),
            maps,
            updates: effects(&start["update_mapgen"])
                .filter(|v| v.is_object())
                .cloned()
                .collect(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioMission {
    pub id: String,
    pub completed_at: Option<u64>,
    pub evidence: Option<QuestEvidence>,
}

impl ScenarioMission {
    fn new(id: &str) -> Self {
        Self {
            id: id.into(),
            completed_at: None,
            evidence: None,
        }
    }

    fn complete(&mut self, at: u64, evidence: QuestEvidence) {
        self.completed_at = Some(at);
        self.evidence = Some(evidence);
    }

    fn hunt(id: &str) -> bool {
        matches!(
            id,
            "MISSION_KILL_NEMESIS" | "MISSION_ASSASSINATION" | "MISSION_ONE_LAST_AUDIT"
        )
    }

    pub fn supports(id: &str) -> bool {
        Self::hunt(id)
            || matches!(
                id,
                "MISSION_DOG_LOVER"
                    | "MISSION_HEIST_DRIVER"
                    | "MISSION_HEIST_NEIGHBORHOOD_WATCH"
                    | "MISSION_HELICOPTER_REFUEL"
                    | "MISSION_LAST_DELIVERY"
                    | "MISSION_ONE_BIG_NEST"
                    | "MISSION_TANK_SUPPLY_RUN"
                    | "MISSION_REACH_REFUGEE_CENTER"
                    | "MISSION_INFECTED_START_FIND_ANTIBIOTICS"
            )
    }
}

impl MissionDefinition {
    pub(crate) fn overmap_target(&self) -> Option<&Value> {
        self.site.target.as_ref()
    }

    /// Only these game starts have a single marked monster and no issuer.
    /// Explicit assignment campaigns still offer the same hunts via an NPC.
    pub fn scenario_hunt(&self) -> bool {
        self.site.game_start
            && ScenarioMission::hunt(&self.id)
            && matches!(
                &self.goal,
                Goal::Assignment(Assignment {
                    action: Objective::Hunt {
                        all: false,
                        pack: [1, 1],
                        group: None,
                        ..
                    },
                    ..
                })
            )
    }

    pub fn scenario_goal(&self) -> bool {
        self.site.scenario
            && ScenarioMission::supports(&self.id)
            && match &self.goal {
                Goal::Visit(map) => {
                    self.site.maps.iter().any(|v| map == v)
                        || (self.id == "MISSION_REACH_REFUGEE_CENTER" && map == "refctr_S3e")
                }
                Goal::Item { item, count: 1 } => {
                    self.id == "MISSION_INFECTED_START_FIND_ANTIBIOTICS" && item == "antibiotics"
                }
                _ => false,
            }
    }

    /// A profession's extra assignment must be a game-start visit. The
    /// refugee center is offered by a computer and has its own progress.
    pub fn profession_visit(&self) -> bool {
        self.site.game_start && self.scenario_goal() && matches!(self.goal, Goal::Visit(_))
    }
}

impl World<'_> {
    pub fn start_scenario_mission(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.scenario_mission().is_none()
                && self
                    .mission_definition(id)
                    .is_some_and(|def| def.scenario_goal() || def.scenario_hunt()),
            "invalid starting mission"
        );
        let state = &mut self.community.as_mut().expect("known mission").state;
        state.scenario = Some(ScenarioMission::new(id));
        Ok(())
    }

    pub fn scenario_mission(&self) -> Option<&ScenarioMission> {
        self.community.as_ref()?.state.scenario.as_ref()
    }

    /// The first mission keeps its original save slot, even if it came
    /// from a profession. Only a simultaneous visit uses this second slot.
    pub fn start_profession_mission(&mut self, id: &str) -> Result<()> {
        ensure!(
            self.elapsed_moves == 0
                && self.scenario_mission().is_some_and(|q| q.id != id)
                && self.profession_mission().is_none()
                && self
                    .mission_definition(id)
                    .is_some_and(MissionDefinition::profession_visit),
            "invalid additional starting mission"
        );
        let c = self.community.as_mut().expect("known mission");
        let def = &c.data.missions()[id];
        let mut hash = crate::fingerprint::Fingerprint::new();
        hash.record(&(c.state.rules, id, &def.site))?;
        c.state.rules = hash.finish();
        c.state.profession = Some(ScenarioMission::new(id));
        Ok(())
    }

    pub fn profession_mission(&self) -> Option<&ScenarioMission> {
        self.community.as_ref()?.state.profession.as_ref()
    }

    /// BN assigns scenario missions first, then profession missions.
    pub fn opening_missions(&self) -> impl Iterator<Item = &ScenarioMission> {
        self.scenario_mission()
            .into_iter()
            .chain(self.profession_mission())
    }

    /// The field has matched both the mission and the marked spawn. BN
    /// closes a mission without an issuer on death, even for a non-player kill.
    pub(super) fn complete_scenario_hunt(&mut self, slot: usize) {
        let zone = self.active_zone().to_owned();
        let c = self.community.as_mut().expect("scenario community");
        let q = c.state.scenario.as_mut().expect("scenario mission");
        let def = &c.data.missions()[&q.id];
        if q.completed_at.is_some() || !def.scenario_hunt() {
            return;
        }
        q.complete(
            self.elapsed_moves,
            QuestEvidence::Field {
                zone,
                progress: FieldProgress::Hunt {
                    slain: [slot].into(),
                },
            },
        );
        if let Some(events) = &mut c.state.events {
            events.finish_scenario_hunt(def);
        }
    }

    pub(super) fn check_scenario(&mut self) {
        if self.elapsed_moves == 0 {
            return;
        }
        // The profession destination can be reached before the antibiotic
        // is picked up or the hunt ends, or after the first job is complete.
        if let Some(evidence) = self
            .profession_mission()
            .and_then(|q| self.visit_evidence(q))
        {
            let state = &mut self.community.as_mut().expect("community").state;
            state
                .profession
                .as_mut()
                .expect("profession")
                .complete(self.elapsed_moves, evidence);
        }
        let Some(q) = self.scenario_mission().filter(|q| q.completed_at.is_none()) else {
            return;
        };
        let goal = &self.mission_definition(&q.id).expect("scenario").goal;
        let evidence = match goal {
            Goal::Visit(_) => {
                let Some(evidence) = self.visit_evidence(q) else {
                    return;
                };
                evidence
            }
            Goal::Item { item, count: 1 } => {
                if !self
                    .map
                    .catalog()
                    .item_kind(item)
                    .is_some_and(|kind| self.count(kind) > 0)
                {
                    return;
                }
                let item = item.clone();
                let Ok(instance) = self.deliver_carried_item(&item) else {
                    return;
                };
                QuestEvidence::Delivery {
                    zone: self.active_zone().to_owned(),
                    position: self.player,
                    instance,
                }
            }
            _ => return,
        };
        let q = self
            .community
            .as_mut()
            .expect("community")
            .state
            .scenario
            .as_mut()
            .expect("scenario");
        q.complete(self.elapsed_moves, evidence);
    }

    fn visit_evidence(&self, q: &ScenarioMission) -> Option<QuestEvidence> {
        if q.completed_at.is_some() {
            return None;
        }
        let Goal::Visit(map) = &self.mission_definition(&q.id)?.goal else {
            return None;
        };
        reached(&self.map, self.player, map).then(|| QuestEvidence::Visit {
            zone: self.active_zone().to_owned(),
            position: self.player,
        })
    }

    pub(super) fn validate_scenario(&self, saved: &State) -> Result<()> {
        self.validate_opening_mission(saved, self.scenario_mission(), saved.scenario.as_ref())?;
        self.validate_opening_mission(saved, self.profession_mission(), saved.profession.as_ref())
    }

    fn validate_opening_mission(
        &self,
        saved: &State,
        initial: Option<&ScenarioMission>,
        mission: Option<&ScenarioMission>,
    ) -> Result<()> {
        let Some(q) = mission else {
            ensure!(initial.is_none(), "missing starting mission");
            return Ok(());
        };
        ensure!(
            initial.is_some_and(|original| original.id == q.id)
                && q.completed_at
                    .map_or(true, |t| t > 0 && t <= self.elapsed_moves),
            "invalid starting mission"
        );
        let def = self
            .mission_definition(&q.id)
            .context("unknown starting mission")?;
        ensure!(
            q.completed_at.is_some() == q.evidence.is_some(),
            "missing scenario evidence"
        );
        match (&def.goal, &q.evidence) {
            (Goal::Assignment(_), evidence) if def.scenario_hunt() => {
                let killed = self.visited_zones().find_map(|zone| {
                    let site = self.zone_map(zone)?.assignment.as_deref()?;
                    let [slot] = site.targets.as_slice() else {
                        return None;
                    };
                    (site.id == q.id && self.hunt_target_slain(zone, *slot))
                        .then_some((zone, *slot))
                });
                match (killed, evidence) {
                    (None, None) => {}
                    (
                        Some((site, slot)),
                        Some(QuestEvidence::Field {
                            zone,
                            progress: FieldProgress::Hunt { slain },
                        }),
                    ) => ensure!(
                        zone == site
                            && saved.populated.contains(zone)
                            && self.creature_deaths() > 0
                            && slain.len() == 1
                            && slain.contains(&slot),
                        "invalid scenario hunt target"
                    ),
                    _ => anyhow::bail!("invalid scenario hunt progress"),
                }
            }
            (Goal::Visit(map), Some(QuestEvidence::Visit { zone, position })) => ensure!(
                self.zone_map(zone)
                    .is_some_and(|m| reached(m, *position, map)),
                "invalid scenario destination"
            ),
            // MGOAL_GO_TO_TYPE checks the tile under the player. Drawing
            // a bank elsewhere in a 120-square area is not a visit.
            (Goal::Visit(map), None) if self.scenario_origin().is_some() => ensure!(
                self.elapsed_moves == 0 || !reached(&self.map, self.player, map),
                "missing scenario visit"
            ),
            (Goal::Visit(map), None) => ensure!(
                q.completed_at.is_none()
                    // A character can start in a bank with a bank visit
                    // assigned. Visits are first recorded after time passes.
                    && (self.elapsed_moves == 0 || !self
                        .visited_zones()
                        .any(|zone| self.zone_map(zone).is_some_and(|m| {
                            m.section
                                .iter()
                                .chain(m.floor_sections.iter())
                                .any(|s| s.map == *map)
                        }))),
                "missing scenario visit"
            ),
            (
                Goal::Item { item, count: 1 },
                Some(QuestEvidence::Delivery {
                    zone,
                    position,
                    instance,
                }),
            ) => ensure!(
                *instance > 0
                    && *instance <= self.items.last_id
                    && self.zone_map(zone).and_then(|m| m.at(*position)).is_some()
                    && self
                        .instance(*instance)
                        .map_or(true, |it| self.item_id(it.kind) == item),
                "invalid scenario hand-in"
            ),
            (Goal::Item { count: 1, .. }, None) => {}
            _ => anyhow::bail!("invalid scenario progress"),
        }
        Ok(())
    }
}

impl MissionDefinition {
    /// These records have a concrete issuer and an implemented start effect.
    /// Other BN updates still require terminals, underground floors or scripts.
    pub fn uses_mission_route(&self) -> bool {
        self.site.expedition
            || self.site.placement.is_some()
            || self.site.encounter.is_some()
            || self.site.route == Some(true)
            || matches!(
                self.id.as_str(),
                "MISSION_GET_RECORD_PATIENT"
                    | "MISSION_GET_RECORD_WEATHER"
                    | "MISSION_GET_RELIC"
                    | "MISSION_REACH_FEMA_CAMP"
                    | "MISSION_REACH_FARM_HOUSE"
                    | "MISSION_EXPLORE_SARCOPHAGUS"
                    | "MISSION_KILL_JABBERWOCK"
                    | "MISSION_KILL_100_Z"
                    | "MISSION_RECRUIT_TRACKER"
                    | "MISSION_GET_BLACK_BOX"
                    | "MISSION_GET_DEPUTY_BADGE"
                    | "MISSION_ROBOFAC_MERC_1_GOLD"
                    | "MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB"
                    | "MISSION_KILL_SLIMES"
                    | "MISSION_HUNT_ANTS"
                    | "MISSION_LEARN_ABOUT_CATTAIL_JELLY"
                    | "MISSION_CABIN_CHEMIST_SET_TRADE_ROUTE"
                    | "MISSION_LUMBERMILL_SET_TRADE_ROUTE"
                    | "MISSION_SCRAPPER_SET_TRADE_ROUTE"
            )
    }

    pub fn route_maps(&self) -> &[String] {
        if let Goal::Visit(map) | Goal::Person { map, .. } = &self.goal {
            std::slice::from_ref(map)
        } else if self.uses_mission_route() && self.id != "MISSION_LEARN_ABOUT_CATTAIL_JELLY" {
            &self.site.maps
        } else {
            &[]
        }
    }

    pub(crate) fn route_updates(&self) -> &[Value] {
        &self.site.updates
    }
}

impl Placement {
    /// Choose the original BN furniture or vault floor in map space, then
    /// retain local coordinates so the regular delivery path rotates once.
    fn locate(self, map: &crate::Map<'_>, rng: &mut crate::random::Random) -> Result<Point> {
        let section = map.section.as_ref().context("missing mission footprint")?;
        let mut preferred = Vec::new();
        let mut fallback = Vec::new();
        for y in 0..24 {
            for x in 0..24 {
                let local = Point { x, y };
                let p = section
                    .translate(local)
                    .context("invalid mission placement")?;
                let cell = map.at(p).context("invalid mission terrain")?;
                if !map.supported(cell)
                    || (cell.terrain.cost == 0
                        && !super::super::items::has_flag(cell, "PLACE_ITEM"))
                    || !crate::Direction::ALL
                        .into_iter()
                        .filter_map(|dir| p.neighbor(dir))
                        .any(|at| map.standing_cost(at).is_some())
                {
                    continue;
                }
                let matches = match self {
                    Self::Diary => cell.furniture.is_some_and(|f| {
                        matches!(
                            f.id.as_str(),
                            "f_bed" | "f_dresser" | "f_indoor_plant" | "f_cupboard"
                        )
                    }),
                    Self::DepositBox => {
                        cell.terrain.id == "t_floor"
                            && crate::Direction::ALL
                                .into_iter()
                                .filter_map(|dir| p.neighbor(dir))
                                .any(|at| {
                                    map.at(at).is_some_and(|c| c.terrain.id == "t_wall_metal")
                                })
                    }
                };
                if matches {
                    preferred.push(local);
                } else if (6..=17).contains(&p.x) && (6..=17).contains(&p.y) {
                    fallback.push(local);
                }
            }
        }
        let choices = if preferred.is_empty() {
            fallback
        } else {
            preferred
        };
        ensure!(!choices.is_empty(), "no valid mission item tile");
        Ok(choices[rng.below(choices.len() as u64) as usize])
    }
}

impl super::CommunityCatalog {
    pub(super) fn prepare_story_sites(
        &mut self,
        id: &str,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<()> {
        let mut seen = std::collections::BTreeSet::new();
        let mut key = Some(id.to_owned());
        let rules = std::sync::Arc::make_mut(&mut self.0);
        while let Some(id) = key.filter(|id| seen.insert(id.clone())) {
            let Some(def) = rules.missions.get_mut(&id) else {
                break;
            };
            key = def.followup.clone();
            let Some(placement) = def.site.placement else {
                continue;
            };
            let Goal::Item { item, count: 1 } = &def.goal else {
                anyhow::bail!("unexpected mission item requirement")
            };
            let mut rng = crate::random::Random(seed ^ 0x7374_6f72_795f_6974);
            let name = match placement {
                Placement::Diary => format!("house_{:02}", 1 + rng.below(6)),
                Placement::DepositBox => {
                    def.events.deposit_escort();
                    // BN mission_end::deposit_box first rolls one in four,
                    // then one in three if the katana roll did not succeed.
                    let weapon = if rng.below(4) == 0 {
                        "katana"
                    } else if rng.below(3) == 0 {
                        "m4a1"
                    } else {
                        "deagle_44"
                    };
                    ensure!(
                        data.item_kind(weapon).is_some(),
                        "missing deposit box reward"
                    );
                    def.rewards.push(super::Gift {
                        item: weapon.into(),
                        count: 1,
                        container: None,
                    });
                    "bank".into()
                }
            };
            let generated = maps.build_start(data, &name, seed)?;
            let at = placement.locate(&generated.map, &mut rng)?;
            def.site.maps = vec![name.clone()];
            def.events.rewards.delivery = Some(super::events::rewards::Delivery {
                map: name,
                item: item.clone(),
                extras: Vec::new(),
                at,
            });
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) enum Encounter {
    Anomaly,
    Microlab,
    Logistics,
    Security,
    Office,
    Photonics,
    Hospital,
    SupplyDrop,
    Ranch,
    Analyzer,
    Convoy,
    Prototype,
    Cabin,
    Prison,
    Necropolis,
}

impl MissionDefinition {
    pub(super) fn enable_chain_route(&mut self) {
        self.site.route = Some(true);
    }

    /// The agreement comes from a mapgen resident. Its item has no floor spawn.
    pub(crate) fn writ_anchor(&self) -> Option<Point> {
        self.site.writ
    }

    pub(crate) fn lab_rooms(&self) -> bool {
        self.site.rooms == Some(true)
    }

    pub(crate) fn encounter(&self) -> Option<Encounter> {
        self.site.encounter
    }

    fn encounter_spec(&self) -> Option<(Encounter, &'static str, &'static str)> {
        Some(match self.id.as_str() {
            "MISSION_ROBOFAC_INTERCOM_3" => (
                Encounter::Photonics,
                "office_tower_collapse_b_a0",
                "template_photonics",
            ),
            "MISSION_GET_ZOMBIE_BLOOD_ANAL" => {
                (Encounter::Hospital, "hospital_2", "software_blood_data")
            }
            "MISSION_SCIENCE_REP_1" => (Encounter::SupplyDrop, "field", "microcentrifuge"),
            "MISSION_FREE_MERCHANTS_EVAC_3" => {
                (Encounter::Ranch, "ranch_camp_67", "commune_prospectus")
            }
            "MISSION_GET_BLACK_BOX_TRANSCRIPT" => {
                (Encounter::Analyzer, "lab", "black_box_transcript")
            }
            "MISSION_ROBOFAC_INTERCOM_4" => (
                Encounter::Anomaly,
                "microlab_portal_elevator_nether_glass",
                "physics_anomaly_epsilon",
            ),
            "MISSION_SCIENCE_REP_4" => (Encounter::Microlab, "microlab_generic", "labmap_mission"),
            "MISSION_SCIENCE_REP_5" => (
                Encounter::Logistics,
                "underground_lab_cargo_stationA_sub_station",
                "classified_file_docmission",
            ),
            "MISSION_TCL_CLEANUP_1" => (
                Encounter::Security,
                "lab_security_z-5",
                "mon_feral_blackops_boss_bioop",
            ),
            "MISSION_GET_RECORD_ACCOUNTING" => {
                (Encounter::Office, "office_tower_1", "record_accounting")
            }
            "MISSION_ROBOFAC_INTERCOM_2" => (Encounter::Convoy, "road_ew", "mind_scan_robofac"),
            "MISSION_ROBOFAC_INTERCOM_1" => (Encounter::Prototype, "field", "robofac_test_data"),
            "MISSION_INVESTIGATE_CULT" => (Encounter::Cabin, "cabin_strange", "etched_skull"),
            "MISSION_INVESTIGATE_PRISON_VISIONARY" => {
                (Encounter::Prison, "prison_1_4", "visions_solitude")
            }
            _ => return None,
        })
    }

    /// A lookup sees the current BN target even before a campaign selects
    /// a rule revision and applies the mission's start update.
    pub fn encounter_map(&self) -> Option<&str> {
        if let Some(map) = self.necropolis_map() {
            return Some(map);
        }
        let (kind, map, target) = self.encounter_spec()?;
        let matches = match (&self.goal, kind) {
            (Goal::KillType(id), Encounter::Security) => id == target && self.kills == 1,
            (Goal::Item { item, count: 1 }, kind) => kind != Encounter::Security && item == target,
            _ => false,
        };
        (self.site.maps.len() == 1 && self.site.maps[0] == map && matches).then_some(map)
    }

    pub(super) fn enable_encounter(&mut self) -> Result<()> {
        let Some((kind, _, _)) = self.encounter_spec() else {
            return Ok(());
        };
        ensure!(
            self.encounter_map().is_some(),
            "unexpected mission objective"
        );
        self.site.encounter = Some(kind);
        Ok(())
    }
}
