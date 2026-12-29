//! The variables of dialogues. BN has one value for each, whoever wrote it
//! last. CRT keeps each of them in one place too, and the name decides which:
//! missions own what they write, and their history explains it. All others
//! belong to the conversations, also those that a save of BN brought along.
//! What a topic writes over the value of a mission stands with the
//! conversations until a mission writes that variable again.
use super::super::{MissionVariables, World};
use super::{conditions::Who, Case, Effects, Memory, Talk, Topics, WAVE};
use std::collections::{BTreeMap, BTreeSet};

/// Variables that CRT's own dialogues with Dave, the scavenger, the scientist
/// and the food fan write or that its missions and places read. Mission
/// definitions add theirs while loading.
pub(super) const KEPT: &[&str] = &[
    "dialogue_foodperson_npc_failed_training",
    "dialogue_foodperson_npc_foodperson_impressed",
    "dialogue_foodperson_npc_foodpersons_sharing",
    "dialogue_foodperson_npc_success_training",
    "dialogue_intercom_completed_free_merchants_hub_delivery_1",
    "dialogue_intercom_completed_robofac_intercom_3",
    "dialogue_necropolis_npc_necro_gave_clearance",
    "general_recruit_beggars_recruited",
    "general_recruit_dave_happy",
    "knowledge_flag_Uyen_teach",
    "mission_Boris_mission_1_cleanup_asked",
    "mission_Dave_Permission",
    "mission_cleanup_promises_Boris_mission_1",
    "mission_docmission_1_micro_got",
    "mission_docmission_5_cleanup_killed",
];

pub(super) type Values = BTreeMap<String, String>;

/// Only a topic can have changed what the game started with, and it never
/// changes what a mission owns.
fn changed_by_topics(now: &Values, start: &Values, who: Who, topics: &Topics) -> bool {
    let keys: BTreeSet<_> = now.keys().chain(start.keys()).collect();
    keys.into_iter()
        .filter(|&key| now.get(key) != start.get(key))
        .all(|key| topics.writes(who, key) && (!topics.keeps(key) || topics.shares(key)))
}

impl Case<'_, '_> {
    pub(super) fn sound_variables(&self) -> bool {
        let none = Values::new();
        let community = self.world.community.as_ref().expect("enabled");
        let topics = &community.data.0.topics;
        let player = |talk: Option<&Memory>| talk.map_or(&none, |talk| &talk.vars).clone();
        let resident = |talk: Option<&Talk>| talk.map_or(&none, |talk| &talk.vars).clone();
        changed_by_topics(
            &player(self.saved.talk.as_ref()),
            &player(community.state.talk.as_ref()),
            Who::Player,
            topics,
        ) && changed_by_topics(
            &resident(self.npc.features.talk.as_ref()),
            &resident(self.start.and_then(|n| n.features.talk.as_ref())),
            Who::Resident,
            topics,
        )
    }
}

impl World<'_> {
    /// Give the conversations what a save of BN brought and no mission owns.
    /// The rules of the wave and the import can come in either order.
    pub(in crate::world) fn hand_over_variables(&mut self) {
        if !self.in_wave(WAVE) {
            return;
        }
        let Some(c) = self.community.as_mut() else {
            return;
        };
        let topics = &c.data.0.topics;
        let Some(events) = c.state.events.as_mut() else {
            return;
        };
        let take = |vars: &mut Values| -> Values {
            let all = std::mem::take(vars).into_iter();
            let (kept, free) = all.partition(|(key, _)| topics.keeps(key));
            *vars = kept;
            free
        };
        let player = take(&mut events.variables.player);
        let residents = events.variables.residents.iter_mut();
        let residents: Vec<_> = residents.map(|(&id, vars)| (id, take(vars))).collect();
        events
            .variables
            .residents
            .retain(|_, vars| !vars.is_empty());
        if !player.is_empty() {
            self.talk_memory_mut().vars.extend(player);
        }
        for (id, vars) in residents.into_iter().filter(|(_, vars)| !vars.is_empty()) {
            self.talk_mut(id).vars.extend(vars);
        }
    }

    /// The one value of a variable, wherever it is kept.
    pub(super) fn talk_variable(&self, id: u32, who: Who, key: &str) -> Option<&str> {
        let c = self.community.as_ref()?;
        let said = || match who {
            Who::Player => c.state.talk.as_ref()?.vars.get(key),
            Who::Resident => self.npc(id)?.features.talk.as_ref()?.vars.get(key),
        };
        let done = || {
            let vars = self.mission_variables()?;
            match who {
                Who::Player => vars.player.get(key),
                Who::Resident => vars.residents.get(&id)?.get(key),
            }
        };
        let topics = &c.data.0.topics;
        let value = if !topics.keeps(key) {
            said()
        } else if topics.shares(key) {
            said().or_else(done)
        } else {
            done()
        };
        value.map(String::as_str)
    }

    /// A mission has written these variables, so what a topic wrote is old.
    pub(in crate::world::community) fn forget_said(&mut self, id: u32, keys: &[(bool, String)]) {
        for (npc, key) in keys {
            let who = if *npc { Who::Resident } else { Who::Player };
            let c = self.community.as_ref().expect("enabled");
            let said = match who {
                Who::Player => c.state.talk.as_ref().map(|talk| &talk.vars),
                Who::Resident => c.state.npcs[id as usize - 1]
                    .features
                    .talk
                    .as_ref()
                    .map(|talk| &talk.vars),
            };
            if said.is_some_and(|vars| vars.contains_key(key)) {
                self.talk_variables(id, who).remove(key);
                self.trim_talk(id);
            }
        }
    }

    /// The variables of a topic's effects. A reply that would write one of a
    /// mission is locked before it gets here.
    pub(super) fn talk_variables(&mut self, id: u32, who: Who) -> &mut Values {
        match who {
            Who::Player => &mut self.talk_memory_mut().vars,
            Who::Resident => &mut self.talk_mut(id).vars,
        }
    }

    /// All that an effect can change on one side, to see what an opener did.
    pub(super) fn talk_state(&self, id: u32, who: Who) -> (Values, Effects) {
        let all = self.dialogue_variables().unwrap_or_default();
        match who {
            Who::Player => {
                let effects = self.talk_memory().map(|memory| memory.effects.clone());
                (all.player, effects.unwrap_or_default())
            }
            Who::Resident => {
                let talk = self.npc(id).and_then(|n| n.features.talk.as_ref());
                let effects = talk.map(|talk| talk.effects.clone());
                let vars = all.residents.get(&id).cloned();
                (vars.unwrap_or_default(), effects.unwrap_or_default())
            }
        }
    }

    /// The variables of the missions and of the conversations together.
    pub fn dialogue_variables(&self) -> Option<MissionVariables> {
        let missions = self.mission_variables();
        let mut all = missions.cloned().unwrap_or_default();
        if let Some(memory) = self.talk_memory() {
            all.player.extend(memory.vars.clone());
        }
        let talks = self
            .npcs()
            .filter_map(|n| Some((n.id, &n.features.talk.as_ref()?.vars)));
        for (id, vars) in talks.filter(|(_, vars)| !vars.is_empty()) {
            let own = all.residents.entry(id).or_default();
            own.extend(vars.clone());
        }
        (missions.is_some() || all != MissionVariables::default()).then_some(all)
    }
}
