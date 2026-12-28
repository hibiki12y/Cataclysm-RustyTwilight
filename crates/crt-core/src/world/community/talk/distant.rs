//! Scenario chat across visible squares. Share the topic stack and the
//! saved rolls with a normal talk, but never run a topic's effects or hooks.
use super::{
    known, Npc, NpcAction, NpcReport, Reply, Scene, TalkLock, TalkStep, World, BACK, DONE,
};
use crate::{
    world::{gates, SaveFault},
    MOVES_PER_TURN,
};
use anyhow::{bail, ensure, Context, Result};

#[cfg(test)]
mod tests;

impl Npc {
    pub(super) fn distant_chat(&self) -> bool {
        self.features.talk.as_ref().is_some_and(|talk| talk.distant)
    }
}

impl Scene<'_, '_> {
    /// Only changing the topic is safe. A trial can award practice, ask for
    /// a lesson or settle a mission even before the chosen outcome runs.
    pub(super) fn distant_lock(&self, reply: &Reply) -> Option<TalkLock> {
        let next = reply.success.next.as_str();
        if reply.trial.is_some()
            || reply.success.acts()
            || reply.failure.acts()
            || next == "TALK_TRAIN"
        {
            return Some(TalkLock::OutOfReach);
        }
        if matches!(next, DONE | BACK) {
            return None;
        }
        if !known(self.topics, next) {
            return Some(TalkLock::Unsupported(next.into()));
        }
        // An apparently plain response can hand over goods on arrival.
        let topic = self.topics.get(next)?;
        topic
            .openers
            .iter()
            .any(|entry| entry.act.acts() && self.opens(entry) != Ok(false))
            .then_some(TalkLock::OutOfReach)
    }
}

impl World<'_> {
    /// Positions in another area use that area's origin. Even an adjacent
    /// speaker there can only exchange words, never a local trade or order.
    fn speaker_in_range(&self, npc: &Npc) -> bool {
        const RANGE: u16 = 24;
        if npc.zone != self.active_zone() {
            return self.sees_parked_resident(npc, RANGE);
        }
        (npc.distant_chat() || !self.npc_in_reach(npc))
            && self.distance_to(self.player, npc.position) <= RANGE
            && self.can_see(npc.position)
    }

    /// BN's chat targets are visible on the same floor within two submaps.
    /// Keep local exchanges, scripted and mission contacts on their original paths.
    /// An approaching speaker does not change the rules of the open talk.
    pub fn can_chat_at_distance(&self, id: u32) -> bool {
        #[cfg(feature = "lua")]
        if self.has_lua_dialogue() {
            return false;
        }
        let Some(npc) = self.npc(id) else {
            return false;
        };
        self.scenario_origin().is_some()
            && self.in_wave(gates::NPC_DIALOGUE_UI)
            && self.senses_enabled()
            && self.hp > 0
            && npc.alive()
            && !npc.hostile
            && !self.is_left_body(id)
            && !self.is_hallu_npc(id)
            && !self.companion_is_asleep(id)
            && !self.boarded_vehicle().is_some_and(|v| v.speed != 0)
            && (npc.distant_chat() || !self.conversing(id))
            && self.speaker_in_range(npc)
            && npc.template != super::super::dave::DAVE
            && !self.quest_contact(id)
            && self.goods_wanted_by() != Some(id)
            && (!self.has_mutation("PROF_FOODP")
                || self.worn_armor_ids().any(|id| {
                    self.instance(id).is_some_and(|it| {
                        matches!(
                            self.item_id(it.kind),
                            "foodperson_mask" | "foodperson_mask_on"
                        )
                    })
                }))
    }

    /// A free action can hide a speaker without advancing the turn clock.
    /// End only the interrupted exchange, keeping their history and effects.
    pub(in crate::world) fn settle_distant_chat(&mut self) {
        let active = self.npcs().find(|n| n.distant_chat()).map(|n| n.id);
        if let Some(id) = active.filter(|&id| !self.can_chat_at_distance(id)) {
            self.drop_mission_talk(id);
        }
    }

    /// Run this after restoring sight, vehicles and residents. The earlier
    /// per-resident save checks still see the initial world's light grid.
    pub(in crate::world) fn validate_distant_chat(&self) -> Result<()> {
        if let Some(npc) = self.npcs().find(|npc| npc.distant_chat()) {
            ensure!(
                self.can_chat_at_distance(npc.id)
                    && self.npcs().filter(|n| self.conversing(n.id)).count() == 1,
                SaveFault::Conversation(npc.name.clone())
            );
        }
        Ok(())
    }

    /// Start, answer or end a scenario chat. Replays use this same entry.
    /// Only the greeting takes a turn. The clock may move the speaker or
    /// cut off the line of sight before the first reply.
    pub fn chat_at_distance(&mut self, id: u32, action: NpcAction) -> Result<NpcReport> {
        ensure!(self.can_chat_at_distance(id), "no visible speaker in range");
        let mut next = self.clone();
        let open = next.conversing(id);
        match action {
            NpcAction::Open if !open => {
                let base = next.speaker_topic(id)?.to_owned();
                next.open_topics(id, &base)?;
                next.talk_mut(id).distant = true;
                next.advance_time(next.elapsed_cost(MOVES_PER_TURN))?;
                if !next.can_chat_at_distance(id) {
                    next.drop_mission_talk(id);
                }
            }
            NpcAction::Reply(index) if open => next.answer_at_distance(id, index)?,
            NpcAction::Leave if open => next.drop_mission_talk(id),
            _ => bail!("not a distant conversation choice"),
        }
        next.trim_talk(id);
        let report = NpcReport {
            id,
            credit: next.npc(id).context("unknown speaker")?.credit,
            talk: Some(TalkStep {
                ended: !next.conversing(id),
                ..Default::default()
            }),
            elapsed: next.elapsed_moves - self.elapsed_moves,
            ..Default::default()
        };
        *self = next;
        Ok(report)
    }

    /// Rebuild the choices from the live topic, just as the view does.
    /// Never enter the adjacent answer pipeline, including on backtracking.
    fn answer_at_distance(&mut self, id: u32, index: usize) -> Result<()> {
        let scene = self.spoken_scene(id).context("unknown speaker")?;
        let open = scene
            .talk()
            .and_then(|t| t.open.last())
            .context("no open conversation")?;
        let choice = scene
            .choices(&open.topic)
            .into_iter()
            .nth(index)
            .context("no such reply")?;
        if let Some(lock) = choice.locked {
            bail!("{lock}");
        }
        let quest = choice.quest.or(scene.quest);
        let (next, item) = (choice.reply.into_owned().success.next, choice.item);
        self.talk_mut(id).quest = quest;
        self.follow_topic(id, &next, item);
        Ok(())
    }
}
