//! Look up the same NPC, quest and faction records that govern a campaign.
pub(crate) mod audit;

use crate::print_ids;
use anyhow::{Context, Result};
use crt_core::community::{CommunityCatalog, Goal};
use serde_json::json;

pub enum Query {
    Npcs(Option<String>),
    Missions(Option<String>),
    Factions(Option<String>),
}

impl Query {
    pub fn run(self, data: &CommunityCatalog) -> Result<()> {
        match self {
            Self::Npcs(None) => print_ids(data.templates().keys().map(String::as_str))?,
            Self::Missions(None) => print_ids(data.missions().keys().map(String::as_str))?,
            Self::Factions(None) => print_ids(data.factions().keys().map(String::as_str))?,
            Self::Npcs(Some(id)) => {
                let npc = data
                    .templates()
                    .get(&id)
                    .with_context(|| format!("unknown NPC {id}"))?;
                let mut record = json!(npc);
                record["occupation"] = json!(data.classes().get(&npc.class));
                record["relations"] = json!(data.factions().get(&npc.faction));
                println!("{record}");
            }
            Self::Missions(Some(id)) => {
                let mission = data
                    .missions()
                    .get(&id)
                    .with_context(|| format!("unknown mission {id}"))?;
                let mut record = json!(mission);
                record["events"] = json!(mission.events);
                record["dialogue"] = json!(mission.dialogue());
                record["description"] = json!(mission.description);
                record["mission_rewards"] = json!(mission.mission_reward_effects());
                record["objective_supported"] = (mission.goal != Goal::Unsupported).into();
                record["starting_mission"] = json!(mission.scenario_goal());
                if let Some(map) = mission.encounter_map() {
                    record["mission_destinations"] = json!([map]);
                } else if mission.scenario_goal() || mission.uses_mission_route() {
                    record["mission_destinations"] = json!(mission.route_maps());
                }
                println!("{record}");
            }
            Self::Factions(Some(id)) => {
                let faction = data
                    .factions()
                    .get(&id)
                    .with_context(|| format!("unknown faction {id}"))?;
                let mut record = json!(faction);
                record["id"] = id.into();
                println!("{record}");
            }
        }
        Ok(())
    }
}
