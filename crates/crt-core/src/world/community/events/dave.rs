use super::super::{
    dave::{DAVE, LAST},
    roof_permission::JOB,
    DaveDialogue, DaveReply,
};
use super::{CommunityCatalog, EventState, Npc, Phase, Quest, QuestStatus, Step, World};
use anyhow::{ensure, Context, Result};

const HAPPY: &str = "npctalk_var_general_recruit_dave_happy";
const RECRUITED: &str = "npctalk_var_general_recruit_beggars_recruited";

fn dialogue<'a>(
    data: &'a CommunityCatalog,
    actors: &[Npc],
    id: u32,
    previous: Option<&Step>,
    recruited: bool,
) -> Option<DaveDialogue<'a>> {
    let offer = data.0.dave_offer.as_ref()?;
    let n = actors.get(id.checked_sub(1)? as usize)?;
    let q = n.quest.as_ref()?;
    if n.template != DAVE
        || n.native_contact.is_some()
        || q.id != LAST
        || q.status != QuestStatus::Completed
        || !n.completed.contains(LAST)
        || !n.other_quests.is_empty()
        || actors
            .iter()
            .any(|other| other.completed.contains(JOB) || other.quests().any(|q| q.id == JOB))
    {
        return None;
    }
    let last = previous
        .filter(|s| s.giver == id)
        .and_then(|s| match s.phase {
            Phase::Dave(choice) => Some(choice),
            _ => None,
        });
    Some(offer.dialogue(last, recruited))
}

impl EventState {
    fn beggars_recruited(&self) -> bool {
        self.variables
            .player
            .get(RECRUITED)
            .is_some_and(|v| v == "yes")
    }

    fn dave_effect(&mut self, n: &mut Npc, choice: DaveReply) {
        match choice {
            DaveReply::Ask => {
                self.variables.player.insert(HAPPY.into(), "yes".into());
            }
            DaveReply::Promise => n.quest = Some(Quest::offered(JOB.to_owned())),
            DaveReply::Invite | DaveReply::Decline => {}
        }
    }

    /// The promise uses a normal Accept event. Reconstruct the temporary
    /// offer only when the previous answer actually allowed the promise.
    pub(super) fn replay_dave(
        &mut self,
        data: &CommunityCatalog,
        actors: &mut [Npc],
        history: &[Step],
        step: &Step,
    ) -> Result<bool> {
        let choice = match step.phase {
            Phase::Dave(reply) => {
                ensure!(
                    step.independent() && step.lesson.is_none() && reply != DaveReply::Promise,
                    "invalid Dave reply"
                );
                reply
            }
            Phase::Accept if step.mission == JOB && data.0.dave_offer.is_some() => {
                DaveReply::Promise
            }
            _ => return Ok(false),
        };
        let scene = dialogue(
            data,
            actors,
            step.giver,
            history.last(),
            self.beggars_recruited(),
        )
        .context("Dave dialogue unavailable")?;
        ensure!(
            scene.replies.iter().any(|r| r.0 == choice),
            "unavailable Dave reply"
        );
        self.dave_effect(&mut actors[step.giver as usize - 1], choice);
        Ok(choice != DaveReply::Promise)
    }
}

impl World<'_> {
    pub fn dave_dialogue(&self, id: u32) -> Option<DaveDialogue<'_>> {
        let c = self.community.as_ref()?;
        c.data.0.dave_offer.as_ref()?;
        self.can_talk(id).ok()?;
        let e = c.state.events.as_ref()?;
        dialogue(
            &c.data,
            &c.state.npcs,
            id,
            e.history.last(),
            e.beggars_recruited(),
        )
    }

    pub(in crate::world::community) fn choose_dave_reply(
        &mut self,
        id: u32,
        choice: DaveReply,
    ) -> Result<()> {
        let scene = self
            .dave_dialogue(id)
            .context("Dave dialogue unavailable")?;
        ensure!(
            scene.replies.iter().any(|r| r.0 == choice),
            "unavailable Dave reply"
        );
        let state = &mut self.community.as_mut().expect("checked dialogue").state;
        let events = state.events.as_mut().expect("checked events");
        events.dave_effect(&mut state.npcs[id as usize - 1], choice);
        if choice != DaveReply::Promise {
            events.history.push(Step::conversation(
                self.elapsed_moves,
                id,
                Phase::Dave(choice),
                None,
            ));
        }
        Ok(())
    }

    pub fn confirms_dave_reply(&self, id: u32, reply: DaveReply, at: u64, message: &str) -> bool {
        let Some(c) = self
            .community
            .as_ref()
            .filter(|c| c.data.0.dave_offer.is_some())
        else {
            return false;
        };
        let Some(step) = c
            .state
            .events
            .as_ref()
            .and_then(|e| e.history.last())
            .filter(|s| s.giver == id && s.at == at)
        else {
            return false;
        };
        if reply == DaveReply::Promise {
            step.phase == Phase::Accept
                && step.mission == JOB
                && c.data.missions()[JOB].events.accepted == message
        } else {
            step.phase == Phase::Dave(reply) && message.is_empty()
        }
    }
}
