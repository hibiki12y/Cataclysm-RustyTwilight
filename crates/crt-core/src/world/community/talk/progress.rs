//! Imported dialogue progress transfer (`chatbin.first_topic`, `met` and
//! `npctalk` variables) and the dialogue mission coverage audit.

use std::collections::{BTreeMap, BTreeSet};

use super::super::{CommunityCatalog, World};
use crate::world::gates;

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
