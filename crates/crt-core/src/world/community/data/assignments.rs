//! Resolve only mission goals with a concrete target, location and action.
//! The ordinary mission loader still owns rewards, followups and deadlines.
use super::{coordinate, effects, optional_text, text, CommunityCatalog, Fingerprint, Goal, Rules};
use crate::Point;
use anyhow::{ensure, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Assignment {
    pub giver: String,
    pub map: String,
    pub at: Point,
    pub action: Objective,
    pub(crate) updates: Vec<Value>,
    /// The overmap search belongs to new native imports. Keep the earlier
    /// local map and assignment fingerprints unchanged.
    #[serde(skip)]
    pub(crate) native_range: Option<[u16; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) extra: Option<super::super::StartSite>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    Hunt {
        monster: String,
        pack: [u16; 2],
        all: bool,
        group: Option<String>,
    },
    Rescue {
        monster: String,
        tool: String,
        pack: [u16; 2],
    },
    Terminal {
        action: String,
        item: Option<String>,
    },
    Dialogue {
        variable: String,
        contacts: Vec<String>,
        required: u16,
        item: Option<String>,
    },
    Eliminate {
        template: String,
    },
    Safety,
}

fn chain_issuer<'a>(id: &str, rules: &'a Rules) -> Option<&'a str> {
    rules.templates.values().find_map(|t| {
        let mut mission = t.mission.as_deref();
        for _ in 0..=rules.missions.len() {
            let current = mission?;
            if current == id {
                return Some(t.id.as_str());
            }
            mission = rules.missions.get(current)?.followup.as_deref();
        }
        None
    })
}

fn issuer(id: &str, rules: &Rules) -> Option<String> {
    // The three non-chain entries come from dialogue and the opening
    // scenario. Choose the actual BN resident when one is named.
    let giver = match id {
        "MISSION_BEGGAR_2_PERMISSION" => "refugee_beggar2",
        "MISSION_FREE_MERCHANTS_HUB_DELIVERY_1" => "evac_merchant",
        _ => chain_issuer(id, rules).unwrap_or("NPC_evac_shelter_survivor"),
    };
    rules
        .templates
        .contains_key(giver)
        .then(|| giver.to_owned())
}

fn point(row: &Value) -> Option<Point> {
    let x = coordinate(&row["x"])?;
    let y = coordinate(&row["y"])?;
    (x < 24 && y < 24).then_some(Point { x, y })
}

impl Assignment {
    pub(super) fn read(id: &str, row: &Value, rules: &Rules) -> Option<Self> {
        let giver = issuer(id, rules)?;
        let start = &row["start"];
        let goal = text(&row["goal"]);
        let mut at = Point { x: 12, y: 12 };
        let mut map =
            optional_text(&start["assign_mission_target"]["om_terrain"]).unwrap_or_default();
        let hunt = |name: &str| Objective::Hunt {
            monster: name.to_owned(),
            pack: [1, 1],
            all: false,
            group: None,
        };
        let terminal = |action: &str, item: Option<&str>| Objective::Terminal {
            action: action.into(),
            item: item.map(str::to_owned),
        };
        let action = match (goal, text(start)) {
            ("MGOAL_KILL_MONSTER", "place_zombie_mom") => {
                map = "house_01".into();
                hunt("mon_zombie")
            }
            ("MGOAL_KILL_NEMESIS", "kill_nemesis") => {
                map = "field".into();
                hunt("mon_zombie_nemesis")
            }
            ("MGOAL_FIND_MONSTER", "place_dog") => {
                map = "house_01".into();
                Objective::Rescue {
                    monster: "mon_dog".into(),
                    tool: "dog_whistle".into(),
                    pack: [1, 1],
                }
            }
            ("MGOAL_KILL_MONSTER" | "MGOAL_KILL_MONSTERS" | "MGOAL_FIND_MONSTER", _) => {
                let mut targets = effects(&start["update_mapgen"])
                    .flat_map(|update| effects(&update["place_monster"]))
                    .filter(|entry| entry["target"] == true);
                let target = targets.next()?;
                if targets.next().is_some() {
                    return None;
                }
                at = point(target)?;
                let monster = optional_text(&target["monster"])
                    .or_else(|| optional_text(&target["group"]))?;
                let pack = match target.get("pack_size") {
                    None => [1, 1],
                    Some(v) if v.is_number() => [u16::try_from(v.as_u64()?).ok()?; 2],
                    Some(v) => serde_json::from_value(v.clone()).ok()?,
                };
                if !(1..=32).contains(&pack[0]) || !(pack[0]..=32).contains(&pack[1]) {
                    return None;
                }
                if goal == "MGOAL_FIND_MONSTER" {
                    let tool =
                        effects(&start["effect"]).find_map(|e| optional_text(&e["u_buy_item"]))?;
                    Objective::Rescue {
                        monster,
                        tool,
                        pack,
                    }
                } else {
                    let group = effects(&start["update_mapgen"])
                        .flat_map(|update| effects(&update["place_monsters"]))
                        .find(|e| e["target"] == true)
                        .and_then(|e| optional_text(&e["monster"]));
                    Objective::Hunt {
                        monster,
                        pack,
                        all: goal == "MGOAL_KILL_MONSTERS",
                        group,
                    }
                }
            }
            ("MGOAL_ASSASSINATE", _) => {
                let (entry, target) = effects(&start["update_mapgen"]).find_map(|entry| {
                    effects(&entry["place_npcs"])
                        .find(|n| n["target"] == true)
                        .map(|target| (entry, target))
                })?;
                let template = optional_text(&target["class"])?;
                rules.templates.get(&template)?;
                at = point(target)?;
                if let Some(m) = optional_text(&entry["om_terrain"]) {
                    map = m;
                }
                Objective::Eliminate { template }
            }
            ("MGOAL_GO_TO", "find_safety") => {
                map = "field".into();
                Objective::Safety
            }
            ("MGOAL_FIND_ANY_ITEM", "place_npc_software") => {
                map = "house_01".into();
                terminal("download_software", Some("software_useless"))
            }
            ("MGOAL_FIND_ANY_ITEM", s @ ("create_lab_console" | "create_ice_lab_console")) => {
                map = if s == "create_lab_console" {
                    "lab"
                } else {
                    "ice_lab"
                }
                .into();
                terminal("download_software", Some(row["item"].as_str()?))
            }
            ("MGOAL_COMPUTER_TOGGLE", _) => match id {
                "MISSION_OLD_GUARD_NEC_COMMO_2" => {
                    map = "shelter_2".into();
                    at = Point { x: 10, y: 9 };
                    terminal("complete_disable_external_power", None)
                }
                "MISSION_OLD_GUARD_NEC_COMMO_3" | "MISSION_OLD_GUARD_NEC_COMMO_4" => {
                    let first = id.ends_with("_3");
                    map = if first {
                        "station_radio"
                    } else {
                        "station_radio_1"
                    }
                    .into();
                    at = Point {
                        x: if first { 17 } else { 18 },
                        y: 13,
                    };
                    terminal("repeater_mod", Some("radio_repeater_mod"))
                }
                _ => return None,
            },
            ("MGOAL_CONDITION", _) => {
                let c = &row["goal_condition"];
                let variable = optional_text(&c["u_has_var"])
                    .or_else(|| optional_text(&c["u_compare_var"]))?;
                let (contacts, required, item) = match variable.as_str() {
                    "Dave_Permission" if c["value"] == "yes" && c["type"] == "mission" => {
                        map = "evac_center_19".into();
                        (vec!["evac_merchant"], 1, None)
                    }
                    "completed_free_merchants_hub_delivery_1"
                        if c["context"] == "intercom" && c["value"] == "yes" =>
                    {
                        (vec!["robofac_intercom"], 1, Some("fema_data".to_owned()))
                    }
                    "Boris_mission_1" if c["context"] == "cleanup_promises" && c["op"] == ">=" => {
                        map = "evac_center_19".into();
                        (
                            vec![
                                "refugee_DanaNunez",
                                "refugee_GarryVilleneuve",
                                "refugee_GuneetSingh",
                                "refugee_FatimaalJadir",
                                "refugee_AleeshaSeward",
                                "refugee_UyenTran",
                            ],
                            u16::try_from(c["value"].as_u64()?).ok()?,
                            None,
                        )
                    }
                    _ => return None,
                };
                if required == 0
                    || usize::from(required) > contacts.len()
                    || !contacts.iter().all(|id| rules.templates.contains_key(*id))
                {
                    return None;
                }
                Objective::Dialogue {
                    variable,
                    contacts: contacts.into_iter().map(str::to_owned).collect(),
                    required,
                    item,
                }
            }
            _ => return None,
        };
        let search = &start["assign_mission_target"];
        // The Isherwood map updates omit z and use the surface. Keep
        // the explicit z requirement on earlier horde assignments.
        let surface = search["z"] == 0
            || (search.get("z").is_none()
                && matches!(
                    id,
                    "MISSION_ISHERWOOD_JESSE_1"
                        | "MISSION_ISHERWOOD_JESSE_2"
                        | "MISSION_ISHERWOOD_CLAIRE_3"
                ));
        let native_range = (search["random"] == true && surface)
            .then(|| {
                let lo = u16::try_from(search["min_distance"].as_u64()?).ok()?;
                let hi = u16::try_from(search["search_range"].as_u64()?).ok()?;
                (lo <= hi && hi > 0).then_some([lo, hi])
            })
            .flatten();
        (!map.is_empty()).then_some(Self {
            native_range,
            giver,
            map,
            at,
            action,
            extra: None,
            updates: effects(&start["update_mapgen"])
                .filter(|u| u.is_object())
                .cloned()
                .collect(),
        })
    }
}

impl CommunityCatalog {
    /// Campaigns without an explicit assignment retain the v36 objective
    /// table. Its fingerprint predates map-bound creatures and terminals.
    pub fn standard(&self) -> Self {
        let mut rules = self.0.as_ref().clone();
        for m in rules.missions.values_mut() {
            if matches!(m.goal, Goal::Assignment(_)) {
                m.goal = Goal::Unsupported;
            }
        }
        rules.hash = rules.standard_hash;
        Self(Arc::new(rules))
    }

    /// Keep the selected field and its marked actors without changing any
    /// resident's offers. The ordinary assignment route still has an issuer.
    pub fn with_scenario_hunt(&self, id: &str) -> Result<Self> {
        let def = self.missions().get(id).context("unknown scenario hunt")?;
        ensure!(def.scenario_hunt(), "invalid scenario hunt");
        let mut catalog = self.standard_chains()?;
        let rules = Arc::make_mut(&mut catalog.0);
        rules.missions.get_mut(id).expect("known hunt").goal = def.goal.clone();
        let mut hash = Fingerprint::new();
        hash.record(&(&*rules, id, &def.site))?;
        rules.hash = hash.finish();
        Ok(catalog)
    }

    /// Direct starts are limited to the actual chain owner, or an opener
    /// explicitly permitted by the BN origins. Keep prior rewards unearned.
    pub fn with_mission(&self, id: &str, giver: Option<&str>) -> Result<(Self, String)> {
        let def = self.missions().get(id).context("unknown mission")?;
        if matches!(def.goal, Goal::Assignment(_)) {
            return self.with_assignment(id, giver);
        }
        ensure!(
            def.goal != Goal::Unsupported
                && (!def.events.world_target
                    || def.events.rewards.delivery.is_some()
                    || matches!(def.goal, Goal::Visit(_) | Goal::Person { .. })),
            "mission requires an unsupported target"
        );
        let owner = chain_issuer(id, &self.0)
            .or_else(|| {
                def.events
                    .rewards
                    .opener
                    .then_some("NPC_evac_shelter_survivor")
            })
            .context("mission requires its original issuer")?;
        ensure!(
            giver.map_or(true, |g| g == owner),
            "incorrect mission giver"
        );
        let mut rules = self.standard().0.as_ref().clone();
        let n = rules
            .templates
            .get_mut(owner)
            .context("unknown mission giver")?;
        ensure!(
            !n.hostile && !rules.factions[&n.faction].hostile,
            "hostile mission giver"
        );
        n.mission = Some(id.into());
        let mut fp = Fingerprint::new();
        fp.record(&(&rules, id, owner))?;
        rules.hash = fp.finish();
        Ok((Self(Arc::new(rules)), owner.into()))
    }

    /// Start at one named step without granting any previous step's credit.
    /// A new catalog belongs exclusively to this campaign and its reloads.
    pub fn with_assignment(&self, id: &str, giver: Option<&str>) -> Result<(Self, String)> {
        let Goal::Assignment(task) = &self.missions().get(id).context("unknown mission")?.goal
        else {
            anyhow::bail!("mission has no field assignment")
        };
        let owner = giver.unwrap_or(&task.giver);
        ensure!(
            owner == task.giver || task.giver == "NPC_evac_shelter_survivor",
            "incorrect mission giver"
        );
        self.with_chain(id, owner)
    }

    fn with_chain(&self, id: &str, owner: &str) -> Result<(Self, String)> {
        let mut rules = self.0.as_ref().clone();
        let npc = rules
            .templates
            .get_mut(owner)
            .context("unknown mission giver")?;
        ensure!(
            !npc.hostile && !rules.factions[&npc.faction].hostile,
            "hostile mission giver"
        );
        npc.mission = Some(id.into());
        let class = npc.class.clone();
        let mut current = Some(id.to_owned());
        // A direct cull starts after the frequency hand-in. It must not
        // infer previous contact with the communications officer.
        let mut radio = self
            .radio_assignment()
            .filter(|_| id != super::super::necropolis::CULL)
            .map(|q| q.id.clone());
        let mut enabled = std::collections::BTreeSet::new();
        while let Some(key) = current.filter(|key| enabled.insert(key.clone())) {
            let Some(def) = rules.missions.get_mut(&key) else {
                break;
            };
            if let Goal::Assignment(a) = &mut def.goal {
                let give = match &mut a.action {
                    Objective::Rescue { tool, .. } => Some(tool.clone()),
                    Objective::Terminal { action, item } if action == "download_software" => {
                        if key == "MISSION_GET_SOFTWARE" {
                            *item = Some(
                                match class.as_str() {
                                    "NC_HACKER" => "software_hacking",
                                    "NC_DOCTOR" => "software_medical",
                                    "NC_SCIENTIST" => "software_math",
                                    _ => "software_useless",
                                }
                                .into(),
                            );
                        }
                        Some("usb_drive".into())
                    }
                    Objective::Terminal { action, item } if action == "repeater_mod" => {
                        item.clone()
                    }
                    _ => None,
                };
                if let Some(item) = give.filter(|it| !def.supplies.iter().any(|g| &g.item == it)) {
                    def.supplies.push(super::Gift {
                        item,
                        count: 1,
                        container: None,
                    });
                }
            }
            current = self.route_followup(def).cloned().or_else(|| radio.take());
        }
        for def in rules.missions.values_mut() {
            if !enabled.contains(&def.id) && matches!(def.goal, Goal::Assignment(_)) {
                def.goal = Goal::Unsupported;
            }
        }
        let mut fp = Fingerprint::new();
        fp.record(&(&rules, id, owner))?;
        rules.hash = fp.finish();
        Ok((Self(Arc::new(rules)), owner.into()))
    }
}

impl CommunityCatalog {
    /// A secondary mission can inherit the BN opener without creating
    /// credit, gifts or dialogue variables for any skipped step.
    fn opener_chain(&self, id: &str) -> bool {
        self.missions()
            .values()
            .filter(|q| q.events.rewards.opener)
            .any(|q| {
                let mut current = Some(q);
                for _ in 0..self.missions().len() {
                    let Some(step) = current else { break };
                    if step.id == id {
                        return true;
                    }
                    current = step.followup.as_ref().and_then(|v| self.missions().get(v));
                }
                false
            })
    }

    /// Bind the resolved BN mutation and implant tables to this new
    /// negotiation. Prior saves retain their original trial thresholds.
    pub fn with_dialogue_modifiers(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        if id != "MISSION_SCIENCE_REP_1" {
            return self.with_anomaly(id, giver, data, maps, seed);
        }
        let mut revised = self.clone();
        let rules = Arc::make_mut(&mut revised.0);
        let task = rules.missions.get_mut(id).context("missing supply job")?;
        task.site.dialogue = Some(super::super::supply::DialogueModifiers::read(data));
        revised.with_anomaly(id, giver, data, maps, seed)
    }

    /// Keep previous intercom routes surface-only. Include the lift in
    /// the site fingerprint before preparing either the full or direct job.
    pub fn with_hub_elevator(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        use super::super::convoy::{JOB, PROTOTYPE};
        const LIGHT: &str = "MISSION_ROBOFAC_INTERCOM_3";
        let mut revised = self.clone();
        if matches!(id, PROTOTYPE | JOB | LIGHT) {
            Arc::make_mut(&mut revised.0)
                .missions
                .get_mut(LIGHT)
                .context("missing Hub clearance job")?
                .site
                .hub_elevator = true;
        }
        revised.with_lab_rooms(id, giver, data, maps, seed)
    }

    /// Direct intercom starts receive only the selected job. The tower
    /// belongs exclusively to the new campaign rules.
    pub fn with_photonics(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        use super::super::convoy::{JOB, PROTOTYPE};
        const LIGHT: &str = "MISSION_ROBOFAC_INTERCOM_3";
        if !matches!(id, PROTOTYPE | JOB | LIGHT) {
            return self.with_hospital_blood(id, giver, data, maps, seed);
        }
        let mut revised = self.clone();
        let rules = Arc::make_mut(&mut revised.0);
        let task = rules
            .missions
            .get_mut(LIGHT)
            .context("missing photonics job")?;
        task.enable_encounter()?;
        ensure!(
            task.rewards
                .iter()
                .any(|s| s.item == "RobofacCoin" && s.count == 4),
            "missing intercom reward"
        );
        task.prepare_photonics(data)?;
        if id == LIGHT {
            revised.with_mission_sites(id, giver, data, maps, seed)
        } else {
            ensure!(
                rules.missions.get(JOB).and_then(|m| m.followup.as_deref()) == Some(LIGHT),
                "invalid photonics follow-up"
            );
            revised.with_robofac_convoy(id, giver, data, maps, seed)
        }
    }

    /// The convoy follows the prototype. Keep the pre-convoy revision
    /// on its original one-stop route, even for continued saves.
    pub fn with_robofac_convoy(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        use super::super::convoy::{JOB, PROTOTYPE};
        if !matches!(id, PROTOTYPE | JOB) {
            return self.with_hospital_blood(id, giver, data, maps, seed);
        }
        let mut source = self.clone();
        let rules = Arc::make_mut(&mut source.0);
        if id == PROTOTYPE {
            let first = rules
                .missions
                .get_mut(PROTOTYPE)
                .context("missing prototype assignment")?;
            first.enable_encounter()?;
            ensure!(
                first.followup.as_deref() == Some(JOB),
                "invalid convoy follow-up"
            );
        }
        let job = rules
            .missions
            .get_mut(JOB)
            .context("missing convoy assignment")?;
        job.enable_encounter()?;
        job.prepare_convoy(data, maps, seed)?;
        source.with_mission_sites(id, giver, data, maps, seed)
    }

    /// BN selects the hospital follow-up at software assignment time
    /// from the actual issuer's class. Other clients keep their own file.
    pub fn with_hospital_blood(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        const JOB: &str = "MISSION_GET_ZOMBIE_BLOOD_ANAL";
        let doctor = |name: &str| {
            self.templates()
                .get(name)
                .is_some_and(|t| t.class == "NC_DOCTOR")
        };
        if id != JOB && !(id == "MISSION_GET_SOFTWARE" && giver.is_some_and(doctor)) {
            return self.with_lab_routes(id, giver, data, maps, seed);
        }
        let owner = giver.unwrap_or("science_rep");
        ensure!(doctor(owner), "hospital assignment requires a doctor");
        let mut revised = self.clone();
        let rules = Arc::make_mut(&mut revised.0);
        let hospital = rules
            .missions
            .get_mut(JOB)
            .context("missing hospital mission")?;
        hospital.enable_encounter()?;
        ensure!(
            ["usb_drive", "vacutainer"].iter().all(|&id| hospital
                .supplies
                .iter()
                .any(|g| g.item == id && g.count == 1))
                && data
                    .item_definition("software_blood_data")
                    .is_some_and(|d| d.flags.contains("DIGITAL")),
            "missing hospital supplies"
        );
        if id != JOB {
            let software = rules.missions.get_mut(id).context("missing software job")?;
            software.enable_chain_route();
            software.followup = Some(JOB.into());
        }
        revised.with_mission_sites(id, Some(owner), data, maps, seed)
    }

    /// The field encounter and its dialogue are enabled together. Starting
    /// at either lab retains its existing assignment without a field visit.
    pub fn with_supply_drop(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        if id != "MISSION_SCIENCE_REP_1" {
            return self.with_ranch_prospectus(id, giver, data, maps, seed);
        }
        let mut revised = self.clone();
        let rules = Arc::make_mut(&mut revised.0);
        let task = rules.missions.get_mut(id).context("missing supply drop")?;
        task.enable_encounter()?;
        task.site.negotiation = Some(super::super::supply::Terms::read(
            rules
                .supply_topic
                .as_ref()
                .context("missing scavenger dialogue")?,
        )?);
        ensure!(
            task.rewards
                .iter()
                .any(|g| g.item == "1st_aid_deluxe" && g.count == 1),
            "missing doctor reward"
        );
        revised.with_mission_sites(id, giver, data, maps, seed)
    }

    /// Keep the two preceding assignments on their original maps and
    /// reserve an actual foreman and the garage for the third step.
    pub fn with_ranch_prospectus(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        let job = "MISSION_FREE_MERCHANTS_EVAC_3";
        if !matches!(
            id,
            "MISSION_FREE_MERCHANTS_EVAC_1" | "MISSION_FREE_MERCHANTS_EVAC_2"
        ) && id != job
        {
            return self.with_office_tower(id, giver, data, maps, seed);
        }
        let mut revised = self.clone();
        let rules = Arc::make_mut(&mut revised.0);
        let task = rules
            .missions
            .get_mut(job)
            .context("missing prospectus job")?;
        task.enable_encounter()?;
        task.ranch_gates(data)?;
        ensure!(
            task.rewards
                .iter()
                .any(|s| s.item == "FMCNote" && s.count == 50),
            "missing merchant notes"
        );
        if id != job {
            rules
                .missions
                .get_mut(id)
                .context("missing merchant job")?
                .enable_chain_route();
        }
        revised.with_mission_sites(id, giver, data, maps, seed)
    }

    /// A working lab is inserted before the sarcophagus only on the
    /// revised route. Existing saves retain their original eastern region.
    pub fn with_mission_terminals(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        if !matches!(
            id,
            "MISSION_GET_FLAG" | "MISSION_GET_BLACK_BOX" | "MISSION_GET_BLACK_BOX_TRANSCRIPT"
        ) {
            return self.with_mission_encounters(id, giver, data, maps, seed);
        }
        let mut revised = self.clone();
        let rules = Arc::make_mut(&mut revised.0);
        let terminal = rules
            .missions
            .get_mut("MISSION_GET_BLACK_BOX_TRANSCRIPT")
            .context("missing transcript job")?;
        terminal.enable_encounter()?;
        ensure!(
            terminal
                .supplies
                .iter()
                .any(|s| s.item == "black_box" && s.count == 1),
            "missing recorder supply"
        );
        if id == "MISSION_GET_FLAG" {
            // The flag itself has no destination. Reserve the later steps
            // without auto-accepting them or giving the player a recorder.
            let flag = rules.missions.get_mut(id).context("missing flag mission")?;
            flag.enable_chain_route();
        }
        revised.with_mission_sites(id, giver, data, maps, seed)
    }

    /// Keep the older security wing for saves that predate the cell blocks.
    /// Mark both routes before computing the mission fingerprint.
    pub fn with_lab_rooms(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        if !matches!(
            id,
            "MISSION_SCIENCE_REP_1"
                | "MISSION_SCIENCE_REP_2"
                | "MISSION_SCIENCE_REP_3"
                | "MISSION_SCIENCE_REP_4"
                | "MISSION_SCIENCE_REP_5"
                | "MISSION_TCL_CLEANUP_1"
        ) {
            return self.with_dialogue_modifiers(id, giver, data, maps, seed);
        }
        let mut source = self.clone();
        let rules = Arc::make_mut(&mut source.0);
        for job in ["MISSION_SCIENCE_REP_5", "MISSION_TCL_CLEANUP_1"] {
            rules
                .missions
                .get_mut(job)
                .context("missing security wing")?
                .site
                .rooms = Some(true);
        }
        source.with_dialogue_modifiers(id, giver, data, maps, seed)
    }

    /// Accept the final Robofac request directly without credit for the
    /// previous assignments. The file is part of the physics lab mapgen.
    pub fn with_anomaly(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        use super::super::convoy::{JOB, PROTOTYPE};
        const LIGHT: &str = "MISSION_ROBOFAC_INTERCOM_3";
        const ANOMALY: &str = "MISSION_ROBOFAC_INTERCOM_4";
        if !matches!(id, PROTOTYPE | JOB | LIGHT | ANOMALY) {
            return self.with_photonics(id, giver, data, maps, seed);
        }
        let mut revised = self.clone();
        let job = Arc::make_mut(&mut revised.0)
            .missions
            .get_mut(ANOMALY)
            .context("missing physics job")?;
        job.enable_encounter()?;
        ensure!(
            job.rewards
                .iter()
                .any(|gift| gift.item == "RobofacCoin" && gift.count == 4),
            "missing physics job payment"
        );
        if id == ANOMALY {
            revised.with_mission_sites(id, giver, data, maps, seed)
        } else {
            ensure!(
                revised
                    .missions()
                    .get(LIGHT)
                    .and_then(|m| m.followup.as_deref())
                    == Some(ANOMALY),
                "invalid physics follow-up"
            );
            revised.with_photonics(id, giver, data, maps, seed)
        }
    }

    /// Add both underground destinations to the doctor's route. The cargo
    /// station's head scientist offers an independent cleanup job on site.
    pub fn with_lab_routes(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        const TRAIN: &str = "MISSION_SCIENCE_REP_4";
        const FILES: &str = "MISSION_SCIENCE_REP_5";
        const CLEAN: &str = "MISSION_TCL_CLEANUP_1";
        if !matches!(
            id,
            "MISSION_SCIENCE_REP_1"
                | "MISSION_SCIENCE_REP_2"
                | "MISSION_SCIENCE_REP_3"
                | TRAIN
                | FILES
                | CLEAN
        ) {
            return self.with_necropolis(id, giver, data, maps, seed);
        }
        let mut source = self.clone();
        let rules = Arc::make_mut(&mut source.0);
        let cargo = rules
            .missions
            .get(FILES)
            .context("missing cargo assignment")?;
        let [update] = cargo.route_updates() else {
            anyhow::bail!("missing holdout")
        };
        let update = update.clone();
        let station = cargo
            .encounter_map()
            .context("invalid cargo assignment")?
            .to_owned();
        let residents = update["place_npcs"]
            .as_array()
            .context("missing lab staff")?;
        ensure!(residents.len() == 4, "invalid lab staff");
        let mut names = std::collections::BTreeSet::new();
        for row in residents {
            let npc = row["class"].as_str().context("missing lab resident")?;
            let at = point(row).context("invalid lab resident location")?;
            ensure!(
                rules
                    .templates
                    .get(npc)
                    .is_some_and(|n| n.faction == "tcl_holdouts")
                    && names.insert(npc),
                "unknown or duplicate lab resident"
            );
            // With a direct start the same scientist is already in the shelter.
            if id != CLEAN || npc != "NPC_scientistquestgiver_docmission" {
                rules
                    .placements
                    .entry(station.clone())
                    .or_default()
                    .push((npc.to_owned(), at));
            }
        }
        let clean = rules
            .missions
            .get_mut(CLEAN)
            .context("missing cleanup job")?;
        ensure!(
            clean
                .supplies
                .iter()
                .filter(|g| g.item == "id_science")
                .map(|g| u32::from(g.count))
                .sum::<u32>()
                == 3
                && clean
                    .rewards
                    .iter()
                    .any(|g| g.item == "classified_file_docmission" && g.count == 1),
            "invalid cleanup mission supplies"
        );
        clean.enable_encounter()?;
        if id == CLEAN {
            clean.site.updates = vec![update];
        } else {
            rules
                .missions
                .get_mut(FILES)
                .context("missing cargo job")?
                .enable_encounter()?;
            if id != FILES {
                rules
                    .missions
                    .get_mut(TRAIN)
                    .context("missing microlab job")?
                    .enable_encounter()?;
            }
            if matches!(id, "MISSION_SCIENCE_REP_2" | "MISSION_SCIENCE_REP_3") {
                rules
                    .missions
                    .get_mut(id)
                    .context("missing lab job")?
                    .enable_chain_route();
            }
        }
        if id == "MISSION_SCIENCE_REP_1" {
            source.with_supply_drop(id, giver, data, maps, seed)
        } else {
            source.with_mission_sites(id, giver, data, maps, seed)
        }
    }

    /// The office floor includes an unconditional account book. Keep the
    /// bank follow-up on the same mission route as the accepted office job.
    pub fn with_office_tower(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        if id != "MISSION_GET_RECORD_ACCOUNTING" {
            return self.with_mission_terminals(id, giver, data, maps, seed);
        }
        let mut source = self.clone();
        Arc::make_mut(&mut source.0)
            .missions
            .get_mut(id)
            .context("missing accounts mission")?
            .enable_encounter()?;
        source.with_mission_sites(id, giver, data, maps, seed)
    }

    /// The captain and the radio operator live in one underground special.
    /// Their offers are made there, including when selected as a direct start.
    pub fn with_necropolis(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        use super::super::necropolis::*;
        let owner = chain_issuer(id, &self.0);
        let underground = super::MissionDefinition::vault_resident(id).is_some();
        if !underground && owner != Some("old_guard_rep") {
            return self.with_supply_drop(id, giver, data, maps, seed);
        }
        let mut source = self.clone();
        let rules = Arc::make_mut(&mut source.0);
        for key in [LINK, LOCATE, CULL, REPEATER] {
            let def = rules
                .missions
                .get_mut(key)
                .context("missing expedition job")?;
            ensure!(
                def.necropolis_map().is_some(),
                "unexpected expedition target"
            );
            def.site.encounter = Some(super::super::Encounter::Necropolis);
        }
        if !underground && id != LINK {
            // Earlier representative jobs still use their original field sites.
            rules
                .missions
                .get_mut(id)
                .context("unknown expedition")?
                .site
                .expedition = true;
        }
        ensure!(
            rules
                .templates
                .get(CAPTAIN)
                .and_then(|t| t.mission.as_deref())
                == Some(LOCATE)
                && rules
                    .templates
                    .get(COMMO)
                    .and_then(|t| t.mission.as_deref())
                    == Some(REPEATER)
                && rules.missions[LOCATE].followup.as_deref() == Some(CULL),
            "missing vault expedition residents"
        );
        let (catalog, owner) = source.with_mission_sites(id, giver, data, maps, seed)?;
        Ok((catalog, if underground { None } else { owner }))
    }

    /// Enable new start effects only in a selected chain. Earlier rule
    /// revisions retain their old map layouts and fingerprints.
    pub fn with_mission_encounters(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        let mut source = self.clone();
        if matches!(
            id,
            "MISSION_GET_RELIC"
                | "MISSION_RECOVER_PRIEST_DIARY"
                | "MISSION_INVESTIGATE_CULT"
                | "MISSION_INVESTIGATE_PRISON_VISIONARY"
                | "MISSION_ROBOFAC_INTERCOM_1"
        ) {
            let mut current = Some(id.to_owned());
            let mut seen = std::collections::BTreeSet::new();
            let rules = Arc::make_mut(&mut source.0);
            while let Some(key) = current.filter(|v| seen.insert(v.clone())) {
                let Some(step) = rules.missions.get_mut(&key) else {
                    break;
                };
                step.enable_encounter()?;
                // This revision included only the first intercom field.
                if key == "MISSION_ROBOFAC_INTERCOM_1" {
                    break;
                }
                current = step.followup.clone();
            }
        }
        source.with_mission_sites(id, giver, data, maps, seed)
    }

    /// Resolve standalone starts separately from the resident's mission book.
    /// Preserve the previous rules for missions with no new destinations.
    pub fn with_mission_sites(
        &self,
        id: &str,
        giver: Option<&str>,
        data: &crate::Catalog,
        maps: &crate::MapLibrary,
        seed: u64,
    ) -> Result<(Self, Option<String>)> {
        let def = self.missions().get(id).context("unknown mission")?;
        let (mut catalog, owner) = if def.scenario_goal() {
            ensure!(giver.is_none(), "starting mission has no quest giver");
            (self.standard(), None)
        } else if def.encounter() == Some(super::super::Encounter::Hospital) {
            let owner = giver.context("missing hospital issuer")?;
            ensure!(
                self.templates()
                    .get(owner)
                    .is_some_and(|t| t.class == "NC_DOCTOR"),
                "invalid hospital issuer"
            );
            let (rules, g) = self.with_chain(id, owner)?;
            (rules, Some(g))
        } else if def.uses_mission_route() && matches!(def.goal, Goal::Assignment(_)) {
            let (rules, owner) = self.with_assignment(id, giver)?;
            (rules, Some(owner))
        } else if def.uses_mission_route() {
            ensure!(def.goal != Goal::Unsupported, "unsupported route objective");
            let owner = chain_issuer(id, &self.0)
                .or_else(|| match id {
                    // NPC_ROBOFAC_INTERCOM.json assigns this via add_mission
                    // in the offer topic, not via mission_offered.
                    "MISSION_ROBOFAC_INTERCOM_1"
                    | "MISSION_ROBOFAC_INTERCOM_2"
                    | "MISSION_ROBOFAC_INTERCOM_3"
                    | "MISSION_ROBOFAC_INTERCOM_4"
                        if def.encounter().is_some() =>
                    {
                        Some("robofac_intercom")
                    }
                    "MISSION_ROBOFAC_MERC_1_GOLD" | "MISSION_ROBOFAC_MERC_1_RETURN_TO_HUB" => {
                        Some("robofac_merc_1")
                    }
                    _ if self.opener_chain(id) => Some("NPC_evac_shelter_survivor"),
                    _ => None,
                })
                .context("mission requires its original issuer")?;
            ensure!(
                giver.map_or(true, |g| g == owner),
                "incorrect mission giver"
            );
            let (rules, g) = self.with_chain(id, owner)?;
            (rules, Some(g))
        } else {
            let (rules, g) = self.with_mission(id, giver)?;
            return Ok((rules, Some(g)));
        };
        catalog.prepare_story_sites(id, data, maps, seed)?;
        let mut hash = Fingerprint::new();
        hash.record(&(catalog.0.as_ref(), id, &owner))?;
        for (name, mission) in catalog.missions() {
            if mission.uses_mission_route() || mission.scenario_goal() {
                hash.record(&(name, &mission.site))?;
            }
        }
        Arc::make_mut(&mut catalog.0).hash = hash.finish();
        Ok((catalog, owner))
    }
}
