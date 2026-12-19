//! Dialogue browsing is free. Keep a cursor and the chosen response in the
//! menu, and reconstruct all text from the live quest and last mission report.

use super::{CommunityInput, CommunityMenu, Mission, Npc};
use crate::mission::CampaignRules;
use crt_core::community::{MissionDefinition, MissionTopic, QuestStatus};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Reading {
    Declined,
    Reply,
}

#[derive(Serialize)]
pub(crate) struct Speech<'a> {
    pub mission: &'a str,
    pub name: &'a str,
    pub topic: MissionTopic,
    pub text: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<&'a str>,
}

impl CommunityMenu {
    fn supports_dialogue(&self, game: &Mission, npc: &Npc) -> bool {
        #[cfg(feature = "lua")]
        if self.lua.is_some() {
            return false;
        }
        !self.field
            && game
                .campaign
                .as_ref()
                .is_some_and(|c| c.rules >= CampaignRules::MissionDialogue)
            && game.world.mission_variables().is_some()
            && game.world.npc_in_reach(npc)
    }

    pub(crate) fn can_decline(&self, game: &Mission, npc: &Npc) -> bool {
        self.supports_dialogue(game, npc)
            && npc
                .quests()
                .nth(self.quest_index)
                .is_some_and(|q| q.status == QuestStatus::Offered)
            && game.world.expedition_offer(npc.id)
    }

    fn recent<'a>(
        &self,
        game: &'a Mission,
        npc: &Npc,
    ) -> Option<(&'a MissionDefinition, MissionTopic)> {
        let report = game.community_report().filter(|r| r.id == npc.id)?;
        // A successful hand-in can replace the selected job immediately.
        // Resolve the completed ID, never the successor's unused success line.
        if let Some(id) = &report.completed {
            return Some((game.world.mission_definition(id)?, MissionTopic::Success));
        }
        if report.input == CommunityInput::Train {
            // Resuming a lesson does not report a second job. The reply
            // still belongs to the assignment that paid for this lesson.
            let lesson = game.world.mission_lessons()?.get(&npc.id)?;
            return Some((
                game.world.mission_definition(lesson.mission.as_deref()?)?,
                MissionTopic::Success,
            ));
        }
        let quest = npc.quests().nth(self.quest_index)?;
        let def = game.world.mission_definition(&quest.id)?;
        match report.input {
            CommunityInput::Accept
            | CommunityInput::Dave(crt_core::community::DaveReply::Promise)
                if quest.accepted_at
                    == Some(game.world.elapsed_moves().checked_sub(report.moves)?)
                    && report.message == def.events.accepted =>
            {
                Some((def, MissionTopic::Accepted))
            }
            CommunityInput::Abandon
                if quest.status == QuestStatus::Failed && report.message == def.events.failure =>
            {
                Some((def, MissionTopic::Failure))
            }
            _ => None,
        }
    }

    pub(crate) fn can_read_reply(&self, game: &Mission, npc: &Npc) -> bool {
        self.supports_dialogue(game, npc) && self.recent(game, npc).is_some()
    }

    pub(crate) fn reading(&self) -> bool {
        self.reading.is_some()
    }

    pub(crate) fn speech<'a>(&self, game: &'a Mission, npc: &Npc) -> Option<Speech<'a>> {
        use MissionTopic::*;
        if !self.supports_dialogue(game, npc)
            || !matches!(
                self.input,
                CommunityInput::Mission
                    | CommunityInput::Accept
                    | CommunityInput::Complete
                    | CommunityInput::Volunteer
                    | CommunityInput::Abandon
            )
        {
            return None;
        }
        let quest = npc.quests().nth(self.quest_index)?;
        let def = game.world.mission_definition(&quest.id)?;
        let (def, topic) = match self.reading {
            Some(Reading::Reply) => self.recent(game, npc)?,
            Some(Reading::Declined) if self.can_decline(game, npc) => (def, Rejected),
            Some(Reading::Declined) => return None,
            None => (
                def,
                match quest.status {
                    QuestStatus::Offered
                        if self.input == CommunityInput::Accept
                            && def.mission_line(Offer).is_some() =>
                    {
                        Offer
                    }
                    QuestStatus::Offered
                        if def.mission_line(Describe).is_some()
                            || def.mission_line(Offer).is_none() =>
                    {
                        Describe
                    }
                    QuestStatus::Offered => Offer,
                    QuestStatus::Active => Inquire,
                    QuestStatus::Completed => Success,
                    QuestStatus::Failed => Failure,
                },
            ),
        };
        let mut text = def.mission_line(topic);
        if topic == Describe && text.is_none() && !def.description.trim().is_empty() {
            text = Some(&def.description);
        }
        let next = if topic == Success {
            // M opens this slot. Other imported jobs use N, and must not
            // be advertised as the active selection after a hand-in.
            def.followup
                .as_deref()
                .filter(|id| quest.status == QuestStatus::Offered && quest.id == *id)
        } else {
            None
        };
        Some(Speech {
            mission: &def.id,
            name: if def.name.trim().is_empty() {
                &def.id
            } else {
                &def.name
            },
            topic,
            text,
            offer: (topic == Describe)
                .then(|| def.mission_line(Offer))
                .flatten()
                .filter(|s| Some(*s) != text),
            advice: matches!(topic, Describe | Offer | Inquire)
                .then(|| def.mission_line(Advice))
                .flatten(),
            next,
        })
    }
}
