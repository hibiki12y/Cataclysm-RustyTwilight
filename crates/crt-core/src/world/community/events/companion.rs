//! BN asks npc_friend on the success topic, after the end effects. A
//! temporary escort can walk with the player without joining their faction.
use super::{BnSave, Duty, Effect, EventState, MissionDefinition, Phase, QuestStatus, World};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;

pub(super) struct Relation {
    ally: bool,
    walking: bool,
    duty: Option<Duty>,
}

impl Relation {
    pub(super) fn apply(&mut self, effect: &Effect) {
        let duty = match effect {
            Effect::Follow => {
                self.ally = true;
                Duty::Follow
            }
            Effect::FollowOnly => Duty::Follow,
            Effect::Guard => Duty::Guard,
            Effect::StopFollowing if !self.ally => Duty::Guard,
            Effect::StopGuard if self.ally => Duty::Follow,
            _ => return,
        };
        self.duty = Some(duty);
        self.walking = duty == Duty::Follow;
    }
}

impl EventState {
    pub(super) fn relation(&self, id: u32, faction: &str) -> Relation {
        Relation {
            ally: self.allies.contains(&id)
                || (self.escorts.is_some() && faction == "your_followers"),
            walking: self.escorts.as_ref().is_some_and(|v| v.contains(&id)),
            duty: None,
        }
    }

    pub(super) fn remember_relation(&mut self, id: u32, relation: Relation) -> Option<Duty> {
        if relation.ally {
            self.allies.insert(id);
            self.stop_escort(id);
        } else if relation.walking {
            if let Some(escorts) = &mut self.escorts {
                escorts.insert(id);
            }
        }
        relation.duty
    }

    pub(super) fn stop_escort(&mut self, id: u32) -> bool {
        self.escorts.as_mut().is_some_and(|v| v.remove(&id))
    }

    pub(super) fn change_company(&mut self, id: u32, phase: Phase) -> bool {
        match phase {
            Phase::Recruit => {
                self.stop_escort(id);
                self.allies.insert(id)
            }
            Phase::StopEscort => self.stop_escort(id),
            _ => unreachable!("not a change of company"),
        }
    }

    /// Preview only the attitude transitions, without running the rest of
    /// the scripts. An active imported job already ran its start hook in BN.
    pub(super) fn companion_after(
        &self,
        id: u32,
        faction: &str,
        def: &MissionDefinition,
        status: QuestStatus,
    ) -> bool {
        if self.escorts.is_none() {
            return false;
        }
        let mut relation = self.relation(id, faction);
        let mut run = |phase, script: &[Effect]| {
            for effect in script {
                relation.apply(effect);
            }
            if self.rewards.is_some() && def.events.rewards.leaves(phase) {
                relation.ally = false;
                relation.walking = false;
            }
        };
        if status == QuestStatus::Offered {
            run(Phase::Accept, &def.events.start);
        }
        if matches!(status, QuestStatus::Offered | QuestStatus::Active) {
            run(Phase::Report, &def.events.end);
        }
        relation.ally || relation.walking
    }
}

impl World<'_> {
    /// Recognize the stock mission_reward condition only in new campaigns.
    /// Earlier saves must keep the full amount even for recruited allies.
    pub fn enable_companion_rewards(&mut self, save: Option<&BnSave>) -> Result<()> {
        let c = self.community.as_mut().context("missing community")?;
        let events = c.state.events.as_mut().context("missing mission events")?;
        ensure!(
            self.elapsed_moves == 0
                && events.history.is_empty()
                && events.escorts.is_none()
                && events
                    .payments
                    .as_ref()
                    .is_some_and(|p| p.scripted_enabled()),
            "companion rewards require a new campaign"
        );
        if c.data.0.companion_rewards {
            let mut escorts = BTreeSet::new();
            for n in &c.state.npcs {
                let contact = save.and_then(|s| s.companion_status(&n.template));
                let (ally, walking) = contact.unwrap_or_default();
                if ally || n.faction == "your_followers" {
                    events.allies.insert(n.id);
                } else if contact.is_some() {
                    // validate_npc_followers drops stale player-side links
                    // when the loaded NPC no longer considers us an ally.
                    events.allies.remove(&n.id);
                }
                if !events.allies.contains(&n.id) && (walking || n.duty == Duty::Follow) {
                    escorts.insert(n.id);
                }
            }
            events.escorts = Some(escorts);
        }
        Ok(())
    }

    /// The same slot and projected relationship control the menu, unpaid
    /// reply, and the actual hand-in, including an end script that says leave.
    pub fn mission_trade_credit_at(&self, id: u32, index: usize) -> Option<u32> {
        let n = self.npc(id)?;
        let q = n.quests().nth(index)?;
        if self.mission_claim_exposed(id, index) {
            return None;
        }
        let c = self.community.as_ref()?;
        let def = c.data.missions().get(&q.id)?;
        if c.state
            .events
            .as_ref()
            .is_some_and(|s| s.companion_after(id, &n.faction, def, q.status))
        {
            return None;
        }
        self.mission_trade_credit(def)
    }
}
