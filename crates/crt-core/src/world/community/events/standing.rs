//! talk_function::mission_success rewards the issuer and their faction
//! before wrap_up runs. An optional refusal of payment is a second reply.
use super::super::{CommunityCatalog, Faction, Reputation, State};
use super::{EventState, Fingerprint, World};
use crate::random::Random;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Changes from successful reports alone. The imported NPC's opinion and
/// any additional change for declining payment remain independently visible.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MissionOpinion {
    pub value: i32,
    pub anger: i32,
    #[serde(default, skip_serializing_if = "super::super::is_zero")]
    pub trust: i32,
    #[serde(default, skip_serializing_if = "super::super::is_zero")]
    pub fear: i32,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Standing {
    rules: u64,
    rng: Random,
    pub(super) opinions: BTreeMap<u32, MissionOpinion>,
    // BN increments all three faction scores by the same amount.
    gains: BTreeMap<String, i32>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    independent: BTreeSet<String>,
}

pub(in crate::world::community) fn cash_to_favor(cents: u32, rolls: &mut Random) -> i32 {
    let scaled = (f64::from(cents) / 100.).sqrt();
    scaled as i32 + i32::from(rolls.uniform() < scaled.fract())
}

impl EventState {
    pub(super) fn mission_success(&mut self, giver: u32, faction: &str, cents: u32) -> Result<()> {
        let Some(standing) = &mut self.standing else {
            return Ok(());
        };
        let favor = cash_to_favor(cents, &mut standing.rng);
        let opinion = standing.opinions.entry(giver).or_default();
        opinion.value = opinion
            .value
            .checked_add(1 + favor / 5)
            .context("mission value overflow")?;
        opinion.anger = opinion
            .anger
            .checked_sub(1)
            .context("mission anger overflow")?;
        let gain = standing.gains.entry(faction.to_owned()).or_default();
        *gain = gain
            .checked_add((1 + favor / 10).min(10))
            .context("faction standing overflow")?;
        Ok(())
    }

    /// Apply the mandatory clear_mission reply to this resident only. The
    /// faction already received its separate mission_success adjustment.
    pub(super) fn scripted_reply(&mut self, giver: u32, change: MissionOpinion) -> Result<()> {
        let standing = self.standing.as_mut().context("missing mission standing")?;
        let opinion = standing
            .opinions
            .get_mut(&giver)
            .context("missing mission success")?;
        opinion.trust = opinion
            .trust
            .checked_add(change.trust)
            .context("mission trust overflow")?;
        opinion.fear = opinion
            .fear
            .checked_add(change.fear)
            .context("mission fear overflow")?;
        opinion.value = opinion
            .value
            .checked_add(change.value)
            .context("mission value overflow")?;
        opinion.anger = opinion
            .anger
            .checked_add(change.anger)
            .context("mission anger overflow")?;
        Ok(())
    }

    /// BN add_new_faction replaces an existing faction of the same name.
    /// The outgoing group already received this mission's gain.
    pub(super) fn leave_faction(&mut self, name: &str) -> String {
        let Some(standing) = &mut self.standing else {
            return "no_faction".into();
        };
        let key = format!("solo_{name}");
        standing.gains.remove(&key);
        standing.independent.insert(key.clone());
        key
    }

    pub(in crate::world::community) fn standing_gain(&self, faction: &str) -> Option<i32> {
        Some(*self.standing.as_ref()?.gains.get(faction).unwrap_or(&0))
    }

    pub(in crate::world::community) fn is_independent(&self, faction: &str) -> bool {
        self.standing
            .as_ref()
            .is_some_and(|s| s.independent.contains(faction))
    }
}

impl World<'_> {
    /// Keep the extra faction data and random stream out of older campaigns.
    pub fn enable_mission_standing(&mut self, seed: u64) -> Result<()> {
        let c = self.community.as_mut().context("missing community")?;
        let events = c.state.events.as_mut().context("missing mission events")?;
        ensure!(
            self.elapsed_moves == 0 && events.history.is_empty() && events.standing.is_none(),
            "mission standing requires a new campaign"
        );
        let mut hash = Fingerprint::new();
        for (id, faction) in c.data.factions() {
            hash.record(&(id, faction.power))?;
        }
        if let Some(t) = &c.data.0.solo_template {
            hash.record(&(t.likes, t.respect, t.power, t.hostile))?;
        }
        events.standing = Some(Standing {
            rules: hash.finish(),
            rng: Random(seed ^ 0x7374_616e_6469_6e67),
            opinions: BTreeMap::new(),
            gains: BTreeMap::new(),
            independent: BTreeSet::new(),
        });
        Ok(())
    }

    /// Keep a former faction visible in a report even after the last
    /// representative has left it.
    pub fn rewarded_factions(&self) -> impl Iterator<Item = &String> {
        self.community
            .as_ref()
            .and_then(|c| c.state.events.as_ref())
            .and_then(|e| e.standing.as_ref())
            .into_iter()
            .flat_map(|s| s.gains.keys())
    }

    pub fn mission_opinions(&self) -> Option<&BTreeMap<u32, MissionOpinion>> {
        let standing = self
            .community
            .as_ref()?
            .state
            .events
            .as_ref()?
            .standing
            .as_ref()?;
        (!standing.opinions.is_empty()).then_some(&standing.opinions)
    }
}

impl State {
    pub(in crate::world::community) fn independent(&self, id: &str) -> bool {
        self.events
            .as_ref()
            .and_then(|e| e.standing.as_ref())
            .is_some_and(|s| s.independent.contains(id))
    }

    pub(in crate::world::community) fn faction_rule<'a>(
        &self,
        data: &'a CommunityCatalog,
        id: &str,
    ) -> Option<&'a Faction> {
        if self.independent(id) {
            data.0.solo_template.as_ref()
        } else {
            data.factions().get(id)
        }
    }

    pub(in crate::world::community) fn valid_factions(&self, data: &CommunityCatalog) -> bool {
        let independent = self
            .events
            .as_ref()
            .and_then(|e| e.standing.as_ref())
            .into_iter()
            .flat_map(|s| &s.independent);
        data.factions()
            .keys()
            .chain(independent)
            .all(|id| self.factions.contains_key(id))
            && self.factions.iter().all(|(id, r)| {
                r.power.is_none()
                    && self
                        .faction_rule(data, id)
                        .is_some_and(|rule| !self.independent(id) || *r == Reputation::from(rule))
            })
            && self
                .solo_relations
                .iter()
                .all(|(id, r)| self.independent(id) && r.power.is_none())
    }

    pub(in crate::world::community) fn trust_mut(&mut self, faction: &str) -> &mut Reputation {
        if self.independent(faction) {
            self.solo_relations
                .entry(faction.to_owned())
                .or_insert(self.factions[faction])
        } else {
            self.factions.get_mut(faction).expect("known faction")
        }
    }
}

impl From<&Faction> for Reputation {
    fn from(faction: &Faction) -> Self {
        Self {
            likes: faction.likes,
            respect: faction.respect,
            power: None,
        }
    }
}

/// Stands in for successful missions, which alone raise a standing.
#[cfg(test)]
impl World<'_> {
    pub(in crate::world) fn earn_standing(&mut self, faction: &str, gain: i32) {
        let community = self.community.as_mut().expect("community");
        let events = community.state.events.as_mut().expect("mission events");
        let standing = events.standing.as_mut().expect("mission standing");
        standing.gains.insert(faction.to_owned(), gain);
    }
}
