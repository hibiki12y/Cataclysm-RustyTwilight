//! Imported dialogue progress transfer (`chatbin.first_topic`, `met` and
//! `npctalk` variables), dialogue mission coverage audit, and non-resident
//! (terminal) mission assignment persistence.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use super::super::{CommunityCatalog, QuestStatus, World};
use crate::world::{features::subsystem::Subsystem, gates};

const MAX_SOURCE_MISSIONS: usize = 256;
const MAX_SOURCE_ID_LEN: usize = 128;

/// One mission assigned by a non-resident source such as a terminal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceMission {
    pub source: String,
    pub mission: String,
    pub status: QuestStatus,
    pub started_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<u64>,
}

fn mission_key<'a>(source: &'a str, mission: &'a str) -> (&'a str, &'a str) {
    (source, mission)
}

fn validate_source_id(source: &str) -> Result<()> {
    ensure!(!source.trim().is_empty(), "empty mission source id");
    ensure!(
        source.len() <= MAX_SOURCE_ID_LEN,
        "mission source id too long"
    );
    ensure!(
        !source.chars().any(char::is_control),
        "mission source id contains control characters"
    );
    Ok(())
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct SourceMissions {
    missions: Vec<SourceMission>,
}

impl Subsystem for SourceMissions {
    fn wave() -> u16 {
        gates::NPC_DIALOGUE_PROGRESS
    }

    fn validate(&self, world: &World<'_>, _initial: &World<'_>) -> Result<()> {
        ensure!(!self.missions.is_empty(), "empty source mission list");
        ensure!(
            self.missions.len() <= MAX_SOURCE_MISSIONS,
            "too many source missions"
        );
        let now = world.elapsed_moves();
        let mut seen = BTreeSet::new();
        for entry in &self.missions {
            validate_source_id(&entry.source)?;
            ensure!(
                !entry.mission.trim().is_empty(),
                "empty source mission definition id"
            );
            let community = world
                .community
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("source missions require community rules"))?;
            ensure!(
                community.data.missions().contains_key(&entry.mission),
                "unknown source mission {}",
                entry.mission
            );
            ensure!(
                entry.started_at <= now,
                "source mission starts in the future"
            );
            match (entry.status, entry.completed_at) {
                (QuestStatus::Active, None) => {}
                (QuestStatus::Completed, Some(done)) => {
                    ensure!(
                        done >= entry.started_at && done <= now,
                        "invalid source mission completion time"
                    );
                }
                _ => anyhow::bail!("inconsistent source mission status"),
            }
            let key = mission_key(&entry.source, &entry.mission);
            if let Some(prev) = seen.last() {
                ensure!(*prev < key, "source missions must be sorted and unique");
            }
            seen.insert(key);
        }
        Ok(())
    }
}

impl World<'_> {
    /// Apply saved BN `chatbin.first_topic` and meeting state to a newly placed
    /// imported resident. Gated strictly on `gates::NPC_DIALOGUE_PROGRESS`.
    pub(in crate::world::community) fn apply_imported_dialogue(
        &mut self,
        id: u32,
        first_topic: &str,
        has_vars: bool,
    ) {
        if !self.in_wave(gates::NPC_DIALOGUE_PROGRESS) {
            return;
        }
        let valid_topic = (!first_topic.trim().is_empty())
            .then_some(first_topic)
            .filter(|&topic| {
                self.community.as_ref().is_some_and(|c| {
                    topic == super::topics::DONE || super::known(&c.data.0.topics, topic)
                })
            })
            .map(str::to_owned);
        if valid_topic.is_none() && !has_vars {
            return;
        }
        let talk = self.talk_mut(id);
        if let Some(topic) = valid_topic {
            talk.first = Some(topic);
        }
        if has_vars {
            talk.met = true;
        }
    }

    /// The topic a conversation with resident `id` will open at: the saved
    /// `talk.first` override if set, otherwise the resident template's `chat`.
    pub fn npc_first_topic(&self, id: u32) -> Option<&str> {
        let npc = self.npc(id)?;
        if let Some(first) = npc.features.talk.as_ref().and_then(|t| t.first.as_deref()) {
            return Some(first);
        }
        let community = self.community.as_ref()?;
        community
            .data
            .0
            .templates
            .get(&npc.template)
            .map(|tpl| tpl.chat.as_str())
    }

    /// Missions started from non-resident sources (e.g. terminals), in
    /// deterministic `(source, mission)` order.
    pub fn source_missions(&self) -> &[SourceMission] {
        if !self.in_wave(gates::NPC_DIALOGUE_PROGRESS) {
            return &[];
        }
        self.features
            .source_missions
            .as_deref()
            .map_or(&[], |state| state.missions.as_slice())
    }

    /// Start any known BN mission directly from a non-resident source such as
    /// a terminal. Rejects unknown missions, duplicates and invalid source ids.
    pub fn start_source_mission(&mut self, source: &str, mission_id: &str) -> Result<()> {
        ensure!(
            self.in_wave(gates::NPC_DIALOGUE_PROGRESS),
            "source missions require newer rules"
        );
        validate_source_id(source)?;
        let community = self
            .community
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("community rules are not enabled"))?;
        ensure!(
            community.data.missions().contains_key(mission_id),
            "unknown mission {mission_id}"
        );
        let count = self
            .features
            .source_missions
            .as_deref()
            .map_or(0, |s| s.missions.len());
        ensure!(count < MAX_SOURCE_MISSIONS, "too many source missions");
        let started_at = self.elapsed_moves();
        let key = mission_key(source, mission_id);
        let state = self
            .features
            .source_missions
            .get_or_insert_with(Box::default);
        let pos = state
            .missions
            .binary_search_by(|entry| mission_key(&entry.source, &entry.mission).cmp(&key))
            .err()
            .ok_or_else(|| anyhow::anyhow!("source mission already started"))?;
        state.missions.insert(
            pos,
            SourceMission {
                source: source.to_owned(),
                mission: mission_id.to_owned(),
                status: QuestStatus::Active,
                started_at,
                completed_at: None,
            },
        );
        Ok(())
    }

    /// Mark an active non-resident source mission as completed.
    pub fn complete_source_mission(&mut self, source: &str, mission_id: &str) -> Result<()> {
        ensure!(
            self.in_wave(gates::NPC_DIALOGUE_PROGRESS),
            "source missions require newer rules"
        );
        let now = self.elapsed_moves();
        let key = mission_key(source, mission_id);
        let state = self
            .features
            .source_missions
            .as_deref_mut()
            .ok_or_else(|| anyhow::anyhow!("source mission not found"))?;
        let index = state
            .missions
            .binary_search_by(|entry| mission_key(&entry.source, &entry.mission).cmp(&key))
            .ok()
            .ok_or_else(|| anyhow::anyhow!("source mission not found"))?;
        let entry = &mut state.missions[index];
        ensure!(
            entry.status == QuestStatus::Active,
            "source mission is not active"
        );
        entry.status = QuestStatus::Completed;
        entry.completed_at = Some(now);
        Ok(())
    }
}

/// Audit every mission in `data` and report why any mission is not directly
/// assigned on a resident template (`MISSION_NULL`, follow-up chain target, or
/// origin/event-assigned without a direct template offer).
pub fn dialogue_mission_gaps(data: &CommunityCatalog) -> BTreeMap<String, &'static str> {
    let direct: BTreeSet<&str> = data
        .0
        .templates
        .values()
        .filter_map(|tpl| tpl.mission.as_deref())
        .collect();
    let followups: BTreeSet<&str> = data
        .missions()
        .values()
        .filter_map(|def| def.followup.as_deref())
        .collect();
    let mut gaps = BTreeMap::new();
    for (id, def) in data.missions() {
        if direct.contains(id.as_str()) {
            continue;
        }
        let reason = if id == "MISSION_NULL" || def.native_goal == "MGOAL_NULL" {
            "null_placeholder"
        } else if followups.contains(id.as_str()) {
            "mission_chain_followup"
        } else {
            "origin_or_dialogue_assigned"
        };
        gaps.insert(id.clone(), reason);
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MapSpec, Point, Wave};
    use serde_json::json;

    #[test]
    fn apply_imported_dialogue_keeps_known_topic_and_ignores_unknown() {
        let data = crate::catalog::checkout::data();
        let community = data.community_catalog().unwrap();
        let spec: MapSpec = serde_json::from_value(json!({
            "rows": [".....", ".....", "....."],
            "fill_ter": "t_floor"
        }))
        .unwrap();
        let mut world = World::new(spec.build(data).unwrap(), Point { x: 2, y: 1 }).unwrap();
        world.enable_wave(Wave::CURRENT).unwrap();
        world.enable_community(community).unwrap();
        let npc = world
            .spawn_npc("NPC_evac_shelter_survivor", Point { x: 3, y: 1 })
            .unwrap();
        let default_topic = community
            .templates()
            .get("NPC_evac_shelter_survivor")
            .unwrap()
            .chat
            .clone();

        // Unknown/modded topic must not poison talk.first; has_vars still marks met.
        world.apply_imported_dialogue(npc, "TALK_UNKNOWN_MOD_TOPIC", true);
        assert_eq!(world.npc_first_topic(npc), Some(default_topic.as_str()));
        assert!(world
            .npc(npc)
            .and_then(|n| n.features.talk.as_ref())
            .is_some_and(|t| t.met && t.first.is_none()));

        // Known non-default topic overrides default and round-trips cleanly.
        let non_default = "TALK_MARLOSS_EVAN_JOTH_1a";
        world.apply_imported_dialogue(npc, non_default, true);
        assert_eq!(world.npc_first_topic(npc), Some(non_default));
        let saved = world.snapshot().unwrap();
        let mut restored = World::new(spec.build(data).unwrap(), Point { x: 2, y: 1 }).unwrap();
        restored.enable_wave(Wave::CURRENT).unwrap();
        restored.enable_community(community).unwrap();
        restored
            .restore_snapshot(&saved, |_| anyhow::bail!("unexpected zone"))
            .unwrap();
        assert_eq!(restored.npc_first_topic(npc), Some(non_default));
    }
}
