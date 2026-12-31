//! Papers that a mission hands out only once. The game already records them, so
//! a reply that gives one uses the same handover as the short talk without
//! topics, and the effect that notes it in BN is read from that record.
use super::super::{
    necropolis::{LIST, SHEET},
    ranch::ITEM as PROSPECTUS,
    NpcReport, VaultTopic, World,
};
use super::{effects::Effect, topics::Outcome};
use anyhow::Result;

/// The effects that say in BN that the player has got a paper.
const MARKS: [(&str, &str); 2] = [("has_og_comm_freq", LIST), ("has_prospectus", PROSPECTUS)];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Paper {
    Prospectus,
    Vault(VaultTopic),
    Writ,
}

impl Outcome {
    /// Whether this gives the paper that the effect stands for.
    pub fn earns(&self, mark: &str) -> bool {
        let paper = MARKS.iter().find(|(effect, _)| *effect == mark);
        let gives = |wanted| {
            let mut effects = self.effects.iter();
            effects.any(|e| matches!(e, Effect::Buy { item, .. } if item == wanted))
        };
        paper.is_some_and(|(_, item)| gives(*item))
    }
}

impl World<'_> {
    /// The kind of paper, if this game keeps a record of the item.
    pub(super) fn paper(&self, item: &str) -> Option<Paper> {
        let vault = (self.expedition()
            || self.in_wave(crate::world::gates::W_NECROPOLIS_CLEARANCE))
            && self.mission_variables().is_some();
        match item {
            PROSPECTUS => self.ranch().map(|_| Paper::Prospectus),
            SHEET => vault.then_some(Paper::Vault(VaultTopic::Report)),
            LIST => vault.then_some(Paper::Vault(VaultTopic::Frequencies)),
            _ => self.tracks_writ(item).then_some(Paper::Writ),
        }
    }

    /// Whether the player got the paper of this effect. None if the effect is
    /// an ordinary one that the conversation itself has to remember.
    pub(super) fn paper_mark(&self, effect: &str) -> Option<bool> {
        let (_, item) = MARKS.iter().find(|(mark, _)| *mark == effect)?;
        Some(match self.paper(item)? {
            Paper::Prospectus => self.ranch()?.issued.is_some(),
            _ => self.mission_variables()?.has_og_comm_freq,
        })
    }

    pub(super) fn offers_paper(&self, id: u32, paper: Paper, item: &str) -> bool {
        match paper {
            Paper::Prospectus => self.prospectus_contact(id),
            Paper::Vault(topic) => self.vault_topic(id) == Some(topic),
            Paper::Writ => self.can_issue_writ(id, item),
        }
    }

    pub(super) fn hand_paper(
        &mut self,
        id: u32,
        paper: Paper,
        item: &str,
        report: &mut NpcReport,
    ) -> Result<()> {
        // The records take the first item of a report. The topic has its own
        // words, so the message stays behind.
        let mut given = NpcReport::default();
        match paper {
            Paper::Prospectus => self.issue_prospectus(&mut given)?,
            Paper::Vault(topic) => self.vault_dialogue(id, topic, &mut given)?,
            Paper::Writ => self.issue_writ(id, Some(item), &mut given)?,
        }
        report.received.append(&mut given.received);
        Ok(())
    }

    /// How many entries of the history an outcome needs. The officers of the
    /// expedition add one for each paper.
    pub(super) fn steps(&self, out: &Outcome) -> usize {
        let vault = |effect: &&Effect| {
            matches!(effect, Effect::Buy { item, .. }
                if matches!(self.paper(item), Some(Paper::Vault(_))))
        };
        out.steps() + out.effects.iter().filter(vault).count()
    }
}
