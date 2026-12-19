//! A survivor can decline ordinary trade credit. The no-payment response
//! changes the giver's opinion and leaves mission-specific rewards intact.
use super::standing::MissionOpinion;
use super::{EventState, Fingerprint, MissionDefinition, Phase, QuestStatus, Step, World};
use crate::random::Random;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Only handle the standard clear-mission reply, with its original divisors.
/// A different topic or an additional scripted effect needs its own handler.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct Terms {
    trust: i32,
    value: i32,
    fear: i32,
    anger: i32,
}

impl Terms {
    pub(in crate::world::community) fn read(topic: &Value, generic: bool) -> Option<Self> {
        let condition = if generic {
            serde_json::json!("mission_has_generic_rewards")
        } else {
            serde_json::json!({"not":"mission_has_generic_rewards"})
        };
        let response = topic["responses"].as_array()?.iter().find(|r| {
            r["topic"] == "TALK_NONE"
                && r["condition"] == condition
                && r["effect"] == "clear_mission"
        })?;
        let opinion = &response["opinion"];
        let relative = &response["mission_opinion"];
        let terms = Self {
            trust: i32::try_from(relative["trust"].as_i64()?).ok()?,
            value: i32::try_from(relative["value"].as_i64()?).ok()?,
            fear: i32::try_from(opinion["fear"].as_i64()?).ok()?,
            anger: i32::try_from(opinion["anger"].as_i64()?).ok()?,
        };
        (opinion.as_object()?.len() == 2
            && relative.as_object()?.len() == 2
            && terms.trust > 0
            && terms.value > 0)
            .then_some(terms)
    }
}

/// Opinion changes from declining payment, separate from the BN contact
/// snapshot and the settlement's faction-wide standing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolunteerOpinion {
    pub trust: i32,
    pub fear: i32,
    pub value: i32,
    pub anger: i32,
    pub waived_credit: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Payments {
    rules: u64,
    rng: Random,
    terms: Option<Terms>,
    pub(super) opinions: BTreeMap<u32, VolunteerOpinion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    scripted: Option<Scripted>,
}

/// The absence of a recognized reply in a mod cannot enable trade credit.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scripted {
    reply: Option<Terms>,
}

impl Payments {
    pub(super) fn scripted_enabled(&self) -> bool {
        self.scripted.is_some()
    }
}

fn eligible(def: &MissionDefinition) -> bool {
    def.generic_rewards && def.value > 0
}

impl EventState {
    pub(super) fn apply_payment(
        &mut self,
        step: &Step,
        def: &MissionDefinition,
        companion: bool,
    ) -> Result<()> {
        if !step.unpaid {
            if step.phase != Phase::Report
                || step.lesson.is_some()
                || (def.generic_rewards && !companion)
            {
                return Ok(());
            }
            let Some(payments) = self.payments.as_mut() else {
                return Ok(());
            };
            let reply = if def.generic_rewards {
                payments.terms
            } else {
                payments.scripted.as_ref().and_then(|s| s.reply)
            };
            let Some(reply) = reply else {
                return Ok(());
            };
            // Both available replies clear the mission with the same opinion.
            // No optional credit has been waived.
            let favor = super::standing::cash_to_favor(def.value, &mut payments.rng);
            return self.scripted_reply(
                step.giver,
                MissionOpinion {
                    trust: favor / reply.trust,
                    fear: reply.fear,
                    value: favor / reply.value,
                    anger: reply.anger,
                },
            );
        }
        ensure!(
            step.phase == Phase::Report && !companion && eligible(def),
            "invalid unpaid report"
        );
        let payments = self.payments.as_mut().context("payment choices disabled")?;
        let terms = payments.terms.context("missing no-payment reply")?;
        // npc_trading::cash_to_favor scales cents to dollars and rolls
        // only the fractional part. Keep this stream independent of combat.
        let favor = super::standing::cash_to_favor(def.value, &mut payments.rng);
        let opinion = payments.opinions.entry(step.giver).or_default();
        opinion.trust = opinion
            .trust
            .checked_add(favor / terms.trust)
            .context("trust overflow")?;
        opinion.value = opinion
            .value
            .checked_add(favor / terms.value)
            .context("value overflow")?;
        opinion.fear = opinion
            .fear
            .checked_add(terms.fear)
            .context("fear overflow")?;
        opinion.anger = opinion
            .anger
            .checked_add(terms.anger)
            .context("anger overflow")?;
        opinion.waived_credit = opinion
            .waived_credit
            .checked_add(u64::from(def.value))
            .context("waived credit overflow")?;
        Ok(())
    }
}

impl World<'_> {
    /// Only new campaigns accept a no-payment report. This extra checksum
    /// keeps earlier mission fingerprints independent of the new reply.
    pub fn enable_mission_payments(&mut self, seed: u64) -> Result<()> {
        let community = self.community.as_mut().context("missing community")?;
        let events = community
            .state
            .events
            .as_mut()
            .context("missing mission events")?;
        ensure!(
            self.elapsed_moves == 0 && events.history.is_empty() && events.payments.is_none(),
            "payment choices require a new campaign"
        );
        let mut hash = Fingerprint::new();
        let terms = community.data.0.payment_terms;
        hash.record(&terms)?;
        for (id, def) in community.data.missions() {
            hash.record(&(id, def.generic_rewards))?;
        }
        events.payments = Some(Payments {
            rules: hash.finish(),
            rng: Random(seed ^ 0x7061_796d_656e_7473),
            terms,
            opinions: BTreeMap::new(),
            scripted: None,
        });
        Ok(())
    }

    /// Only mission_reward grants trade credit in BN. Scripted end effects
    /// still run when the success topic offers only clear_mission.
    pub fn enable_scripted_rewards(&mut self) -> Result<()> {
        let community = self.community.as_mut().context("missing community")?;
        let events = community
            .state
            .events
            .as_mut()
            .context("missing mission events")?;
        let payments = events.payments.as_mut().context("missing payment rules")?;
        ensure!(
            self.elapsed_moves == 0
                && events.history.is_empty()
                && events.standing.is_some()
                && payments.scripted.is_none(),
            "scripted rewards require a new campaign"
        );
        payments.scripted = Some(Scripted {
            reply: community.data.0.scripted_terms,
        });
        Ok(())
    }

    /// Nominal mission value also determines standing, even when the
    /// author disabled the trade reward. Retain old campaigns' convention.
    pub fn mission_trade_credit(&self, def: &MissionDefinition) -> Option<u32> {
        (def.generic_rewards || !self.payments().is_some_and(|p| p.scripted.is_some()))
            .then_some(def.value)
    }

    fn payments(&self) -> Option<&Payments> {
        self.community
            .as_ref()?
            .state
            .events
            .as_ref()?
            .payments
            .as_ref()
    }

    pub fn can_decline_payment(&self, id: u32, index: usize) -> bool {
        self.payments().is_some_and(|p| p.terms.is_some())
            && self.npc(id).is_some_and(|n| {
                n.alive()
                    && !n.hostile
                    && n.zone == self.active_zone()
                    && self.npc_in_reach(n)
                    && n.quests()
                        .nth(index)
                        .is_some_and(|q| q.status == QuestStatus::Active)
            })
            && self.npc_quest_at(id, index).is_some_and(eligible)
            && self.mission_trade_credit_at(id, index).is_some()
    }

    pub fn volunteer_opinions(&self) -> Option<&BTreeMap<u32, VolunteerOpinion>> {
        self.payments()
            .map(|p| &p.opinions)
            .filter(|v| !v.is_empty())
    }

    /// Check that the last action displayed after loading agrees with the
    /// actual decision, even if the follow-up replaced the completed quest.
    pub fn confirms_mission_payment(
        &self,
        npc: u32,
        mission: &str,
        at: u64,
        unpaid: bool,
        training: bool,
    ) -> bool {
        let Some(events) = self
            .community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
        else {
            return !unpaid && !training;
        };
        if events.payments.is_none() {
            return !unpaid && !training;
        }
        events.history.iter().rev().any(|event| {
            event.giver == npc
                && event.at == at
                && event.phase == Phase::Report
                && event.mission == mission
                && event.unpaid == unpaid
                && event.lesson.is_some() == training
        })
    }
}
