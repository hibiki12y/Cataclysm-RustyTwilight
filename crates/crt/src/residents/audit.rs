//! Run real campaign setup and the first interaction without writing a slot.
//! Reports distinguish field issuers from jobs accepted at the shelter.
//! A successful start says nothing about completing the rest of the chain.
use crate::{
    checkpoint,
    compat::{self, Compatibility},
    controls::Session,
    mission::{InjuryStart, Start},
};
use anyhow::{ensure, Context, Result};
use crt_core::{
    community::{MissionDefinition, QuestStatus},
    overmap::Building,
    Catalog, MapLibrary, Survivor,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Origin {
    Shelter,
    Field,
    Scenario,
}

#[derive(Serialize)]
struct Destination {
    map: String,
    region: [i32; 2],
    floors: Vec<i8>,
}
impl Destination {
    fn new(site: &Building<'_>, region: [i32; 2]) -> Self {
        Self {
            map: site.id.clone(),
            region,
            floors: site.elevations().collect(),
        }
    }
}

#[derive(Default, Serialize)]
struct Record {
    origin: Option<Origin>,
    issuer: Option<String>,
    route: Vec<Destination>,
    chain: Vec<String>,
    active: bool,
    resumed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

struct Audit<'a> {
    data: &'a Catalog,
    maps: &'a MapLibrary,
    seed: u64,
    setup: Option<Compatibility>,
}
impl Audit<'_> {
    fn check(&self, id: &str, result: &mut Record) -> Result<()> {
        let start = Start {
            campaign: true,
            quest_id: Some(id),
            survivor: Some(Survivor::new(self.data)),
            seed: Some(self.seed),
            combat: true,
            ranged: true,
            injury_start: Some(InjuryStart { wound: None }),
            ..Default::default()
        };
        let mut mission = start
            .prepare(self.data, Some(self.maps))
            .context("campaign setup")?;
        compat::activate(&mut mission, self.data, self.setup.clone(), &[])?;
        mission.activate_start()?;
        let c = mission.campaign.as_ref().context("missing campaign")?;
        ensure!(
            c.quest_id.as_deref() == Some(id),
            "wrong assignment at startup"
        );
        result.chain = mission
            .world
            .campaign_mission_chain(id)
            .context("resolving follow-up missions")?
            .into_iter()
            .map(str::to_owned)
            .collect();
        result.route = c
            .field_route
            .iter()
            .map(|(coord, b)| Destination::new(b, [coord.x, coord.y]))
            .collect();
        if let Some(site) = c.quest_site.as_ref().filter(|_| result.route.is_empty()) {
            let region = Building::REGION;
            result
                .route
                .push(Destination::new(site, [region.x, region.y]));
        }
        let origin = if let Some(giver) = &c.quest_giver {
            result.issuer = Some(giver.clone());
            Origin::Shelter
        } else if let Some(giver) = MissionDefinition::vault_resident(id) {
            result.issuer = Some(giver.to_owned());
            ensure!(!result.route.is_empty(), "missing route to field issuer");
            Origin::Field
        } else {
            ensure!(
                mission
                    .world
                    .scenario_mission()
                    .is_some_and(|s| s.id == id && s.completed_at.is_none()),
                "missing starting mission"
            );
            Origin::Scenario
        };
        result.origin = Some(origin);
        let mut session = Session::new(mission);
        if origin == Origin::Shelter {
            session
                .replay("\"a.")
                .context("accepting the shelter offer")?;
            ensure!(
                session.mission.world.npcs().any(|npc| Some(&npc.template)
                    == result.issuer.as_ref()
                    && npc
                        .quests()
                        .any(|q| q.id == id && q.status == QuestStatus::Active)),
                "the issuer did not activate this offer"
            );
        }
        result.active = origin != Origin::Field;
        let bytes = checkpoint::encode(self.data, &session).context("saving the start")?;
        let reopened = checkpoint::decode_with_maps(&bytes, self.data, self.maps)
            .context("restoring the start")?;
        ensure!(
            checkpoint::encode(self.data, &reopened)? == bytes,
            "saving again changed the checkpoint"
        );
        result.resumed = true;
        Ok(())
    }
}

#[derive(Serialize)]
struct Summary {
    seed: u64,
    checked: usize,
    started: usize,
    active: usize,
    shelter_accepted: usize,
    scenarios: usize,
    field_issuers: usize,
    resumed: usize,
    missions: BTreeMap<String, Record>,
}

pub fn run(
    data: &Catalog,
    maps: &MapLibrary,
    seed: u64,
    setup: Option<Compatibility>,
    selected: Option<&str>,
) -> Result<()> {
    let missions = data.community_catalog()?.missions();
    if let Some(id) = selected {
        ensure!(missions.contains_key(id), "unknown mission {id}");
    }
    let audit = Audit {
        data,
        maps,
        seed,
        setup,
    };
    let missions: BTreeMap<_, _> = missions
        .keys()
        .filter(|id| selected.map_or(true, |chosen| chosen == *id))
        .map(|id| {
            let mut result = Record::default();
            if let Err(error) = audit.check(id, &mut result) {
                result.error = Some(format!("{error:#}"));
            }
            (id.clone(), result)
        })
        .collect();
    let report = Summary {
        seed,
        checked: missions.len(),
        started: missions
            .values()
            .filter(|entry| entry.origin.is_some())
            .count(),
        active: missions.values().filter(|entry| entry.active).count(),
        shelter_accepted: missions
            .values()
            .filter(|entry| entry.origin == Some(Origin::Shelter) && entry.active)
            .count(),
        scenarios: missions
            .values()
            .filter(|entry| entry.origin == Some(Origin::Scenario))
            .count(),
        field_issuers: missions
            .values()
            .filter(|entry| entry.origin == Some(Origin::Field))
            .count(),
        resumed: missions.values().filter(|entry| entry.resumed).count(),
        missions,
    };
    println!("{}", serde_json::to_string(&report)?);
    Ok(())
}
