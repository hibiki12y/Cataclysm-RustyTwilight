//! A reply that gives a mission, the `add_mission` of BN. The mission is no
//! part of the chain of the resident, so the resident remembers that a
//! conversation gave it.
use super::super::{Goal, Npc, NpcAction, NpcReport, Quest, QuestStatus, World};
use super::TalkLock;
use crate::world::gates;
use anyhow::{ensure, Context, Result};

impl Npc {
    /// Whether a conversation, not the chain of the resident, gave it.
    pub(in crate::world::community) fn gave(&self, mission: &str) -> bool {
        let talk = self.features.talk.as_ref();
        talk.is_some_and(|talk| talk.given.contains(mission))
    }

    /// The mission that all of the game acts on. The history of missions
    /// does this again when it reads an acceptance.
    pub(in crate::world::community) fn put_first(&mut self, mission: &str) -> Result<()> {
        let index = self.quests().position(|q| q.id == mission);
        if let Some(index) = index {
            return self.select_quest(index);
        }
        if let Some(old) = self.quest.replace(Quest::offered(mission.to_owned())) {
            self.other_quests.push(old);
        }
        Ok(())
    }
}

impl World<'_> {
    /// Why the resident cannot give this mission now.
    pub(super) fn gift_lock(&self, id: u32, mission: &str) -> Option<TalkLock> {
        let open = self.in_wave(gates::NPC_DIALOGUE_PROGRESS)
            && self
                .clone()
                .give_mission(id, mission, &mut NpcReport::default())
                .is_ok();
        (!open).then(|| TalkLock::Unsupported(mission.to_owned()))
    }

    /// Put the mission first among those of the resident, then accept it as
    /// any offer.
    pub(super) fn give_mission(
        &mut self,
        id: u32,
        mission: &str,
        report: &mut NpcReport,
    ) -> Result<()> {
        let def = self
            .mission_definition(mission)
            .context("unknown mission")?;
        ensure!(def.goal != Goal::Unsupported, "unsupported mission");
        let npc = self.npc_mut(id);
        // An imported save checks each job against its source.
        ensure!(
            npc.quests().all(|q| q.native_uid.is_none()),
            "imported mission history"
        );
        let old = npc.quests().find(|q| q.id == mission);
        let fresh = old.is_none();
        ensure!(
            old.map_or(true, |q| q.status == QuestStatus::Offered),
            "already taken"
        );
        npc.put_first(mission)?;
        if fresh {
            let talk = npc.features.talk.get_or_insert_with(Default::default);
            talk.given.insert(mission.to_owned());
        }
        self.talk_mut(id).quest = Some(0);
        self.perform_npc(id, NpcAction::Accept, report)
    }
}
