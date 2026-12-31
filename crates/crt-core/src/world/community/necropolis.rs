//! The Old Guard expedition is a single four-storey special. The captain and
//! the communications team have distinct NPC dialogue and independent jobs.
use super::{
    events::Phase, Encounter, Gift, Goal, MissionDefinition, MissionVariables, Npc, NpcReport,
    QuestStatus, World,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

pub(super) const LINK: &str = "MISSION_OLD_GUARD_REP_5";
pub(super) const LOCATE: &str = "MISSION_OLD_GUARD_NEC_1";
pub(super) const CULL: &str = "MISSION_OLD_GUARD_NEC_2";
pub(super) const REPEATER: &str = "MISSION_OLD_GUARD_NEC_COMMO_1";
pub(super) const CAPTAIN: &str = "old_guard_necropolis_cpt";
pub(super) const COMMO: &str = "old_guard_necropolis_commo";
/// The officers hand out both papers. The game records only who has the list.
pub(super) const SHEET: &str = "necropolis_datasheet";
pub(super) const LIST: &str = "necropolis_freq";
pub(super) const CLEARANCE: &str = "npctalk_var_dialogue_necropolis_npc_necro_gave_clearance";

impl super::CommunityCatalog {
    /// The operator can start a separate chain on the captain's floor.
    /// Its three outdoor terminals need ordinary sites beyond the vault.
    pub(crate) fn radio_assignment(&self) -> Option<&MissionDefinition> {
        let commo = self
            .missions()
            .get(REPEATER)
            .filter(|q| q.underground_issuer())?;
        self.missions()
            .get(commo.followup.as_ref()?)
            .filter(|q| matches!(q.goal, Goal::Assignment(_)))
    }
}

impl MissionDefinition {
    pub fn vault_resident(id: &str) -> Option<&'static str> {
        match id {
            LOCATE | CULL => Some(CAPTAIN),
            REPEATER => Some(COMMO),
            _ => None,
        }
    }

    pub fn underground_issuer(&self) -> bool {
        self.encounter() == Some(Encounter::Necropolis) && Self::vault_resident(&self.id).is_some()
    }

    /// Whether clearance applies to this mission: expedition encounters always
    /// require it, and from `W_NECROPOLIS_CLEARANCE` standard games do too (#482).
    pub(super) fn vault_mission(&self, standard_clearance: bool) -> bool {
        self.underground_issuer()
            || (standard_clearance && Self::vault_resident(&self.id).is_some())
    }

    pub(super) fn necropolis_map(&self) -> Option<&'static str> {
        let expected = match (self.id.as_str(), &self.goal) {
            (LINK, Goal::Item { item, count: 1 }) if item == "necropolis_datasheet" => {
                "necropolis_a_29"
            }
            (LOCATE, Goal::Item { item, count: 1 })
                if item == "necropolis_freq" && self.site.maps.is_empty() =>
            {
                return Some("necropolis_c_23")
            }
            (CULL, Goal::KillType(id)) if id == "mon_charred_nightmare" && self.kills == 20 => {
                "necropolis_c_44"
            }
            (REPEATER, Goal::Item { item, count: 1 })
                if item == "radio_repeater_mod"
                    && self
                        .supplies
                        .iter()
                        .any(|g| g.item == "repeater_mod_guide" && g.count == 1) =>
            {
                "necropolis_c_23"
            }
            _ => return None,
        };
        (self.site.maps == [expected]).then_some(expected)
    }
}

/// BN topics selected by the player's credentials and current jobs.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VaultTopic {
    Marshal,
    Military,
    Report,
    Frequencies,
}

impl VaultTopic {
    pub fn id(self) -> &'static str {
        match self {
            Self::Marshal => "TALK_OLD_GUARD_NEC_CPT_MARSHAL",
            Self::Military => "TALK_OLD_GUARD_NEC_CPT_MILITARY",
            Self::Report => "TALK_OLD_GUARD_NEC_CPT_REPORT",
            Self::Frequencies => "TALK_OLD_GUARD_NEC_COMMO_FREQ",
        }
    }

    pub(super) fn available<'b>(
        self,
        def: &MissionDefinition,
        resident: &Npc,
        mut actors: impl Iterator<Item = &'b Npc>,
        standard_clearance: bool,
    ) -> bool {
        let (who, required) = match self {
            Self::Marshal | Self::Military => (CAPTAIN, None),
            Self::Report => (CAPTAIN, Some(LINK)),
            Self::Frequencies => (COMMO, Some(LOCATE)),
        };
        def.vault_mission(standard_clearance)
            && resident.template == who
            && required.map_or(true, |id| {
                actors.any(|n| {
                    n.quests()
                        .any(|q| q.id == id && q.status == QuestStatus::Active)
                })
            })
    }
}

impl MissionVariables {
    fn cleared(&self) -> bool {
        self.player.get(CLEARANCE).is_some_and(|v| v == "yes")
    }
    pub(super) fn vault_offer(&self, def: &MissionDefinition, standard_clearance: bool) -> bool {
        !def.vault_mission(standard_clearance)
            || self.cleared() && (def.id != REPEATER || self.has_og_comm_freq)
    }

    pub(super) fn vault_effect(&mut self, topic: VaultTopic) -> Result<()> {
        match topic {
            VaultTopic::Marshal | VaultTopic::Military => {
                ensure!(!self.cleared(), "already cleared");
                self.player.insert(CLEARANCE.into(), "yes".into());
            }
            VaultTopic::Report => ensure!(self.cleared(), "missing clearance"),
            VaultTopic::Frequencies => {
                ensure!(
                    self.cleared() && !self.has_og_comm_freq,
                    "invalid frequency request"
                );
                self.has_og_comm_freq = true;
            }
        }
        Ok(())
    }
}

impl World<'_> {
    pub(in crate::world) fn expedition_badge(&self, item: crate::Item) -> bool {
        self.item_id(item) == "badge_marshal"
            && (self.expedition() || self.in_wave(super::super::gates::W_NECROPOLIS_CLEARANCE))
    }

    /// Whether this campaign has the officers and their jobs.
    pub(super) fn expedition(&self) -> bool {
        self.mission_definition(LOCATE)
            .is_some_and(MissionDefinition::underground_issuer)
    }

    /// Keep older rule revisions and the representative's opening offer intact.
    pub fn expedition_offer(&self, id: u32) -> bool {
        let standard = self.in_wave(super::super::gates::W_NECROPOLIS_CLEARANCE);
        self.npc_quest(id).map_or(true, |d| {
            !d.vault_mission(standard)
                || self
                    .mission_variables()
                    .is_some_and(|v| v.vault_offer(d, standard))
        })
    }

    pub fn vault_clearance_topic(&self, id: u32) -> Option<VaultTopic> {
        self.vault_topic(id)
            .filter(|t| matches!(t, VaultTopic::Marshal | VaultTopic::Military))
    }

    pub fn vault_topic(&self, id: u32) -> Option<VaultTopic> {
        let standard = self.in_wave(super::super::gates::W_NECROPOLIS_CLEARANCE);
        let def = self.npc_quest(id)?;
        if !def.vault_mission(standard) {
            return None;
        }
        let resident = self.npc(id)?;
        if !resident.alive() || resident.hostile || resident.zone != self.active_zone() {
            return None;
        }
        let vars = self.mission_variables()?;
        let has_trait =
            |name| self.has_mutation(name) || self.training().is_some_and(|t| t.has_trait(name));
        let topic = match resident.template.as_str() {
            CAPTAIN if !vars.cleared() => {
                if has_trait("PROF_FED")
                    || self.worn_armor_ids().any(|key| {
                        self.instance(key)
                            .is_some_and(|i| self.item_id(i.kind) == "badge_marshal")
                    })
                {
                    VaultTopic::Marshal
                } else if has_trait("PROF_MILITARY") {
                    VaultTopic::Military
                } else {
                    return None;
                }
            }
            CAPTAIN if !self.can_hand_in_object(SHEET) => VaultTopic::Report,
            COMMO if vars.cleared() && !vars.has_og_comm_freq => VaultTopic::Frequencies,
            _ => return None,
        };
        topic
            .available(def, resident, self.npcs(), standard)
            .then_some(topic)
    }

    pub(super) fn vault_dialogue(
        &mut self,
        id: u32,
        topic: VaultTopic,
        report: &mut NpcReport,
    ) -> Result<()> {
        self.mission_event(id, Phase::Vault(topic))?;
        if let Some(text) = self
            .community
            .as_ref()
            .and_then(|c| c.data.0.greetings.get(topic.id()))
        {
            report.message.clone_from(text);
        }
        let item = match topic {
            VaultTopic::Report => SHEET,
            VaultTopic::Frequencies => LIST,
            _ => return Ok(()),
        };
        self.pay_gifts(
            &[Gift {
                item: item.into(),
                count: 1,
                container: None,
            }],
            report,
        )
    }
}
