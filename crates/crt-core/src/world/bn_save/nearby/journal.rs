//! A mission type can occur more than once, even for the same resident.
//! The avatar owns the history. The overmap owns the offers, and master.gsav
//! owns the identity and terms of each mission instance.
use super::{actors::decode, valid_id, BnSave, Inventory, Source};
use crate::{
    community::{Goal, MissionDefinition, NativeContact, Quest, QuestStatus, Reputation},
    Catalog, MOVES_PER_TURN,
};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};

const MAX_RECORDS: usize = 8192;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Avatar {
    id: i32,
    active_mission: Option<i32>,
    active_missions: Vec<i32>,
    completed_missions: Vec<i32>,
    failed_missions: Vec<i32>,
    followers: Vec<i32>,
}

impl Avatar {
    fn history(&self) -> impl Iterator<Item = (i32, QuestStatus)> + '_ {
        use QuestStatus::*;
        [
            (&self.active_missions, Active),
            (&self.completed_missions, Completed),
            (&self.failed_missions, Failed),
        ]
        .into_iter()
        .flat_map(|(ids, status)| ids.iter().map(move |&id| (id, status)))
    }

    fn validate(&self) -> Result<()> {
        let mut ids = HashSet::new();
        ensure!(
            self.history().all(|(uid, _)| uid > 0 && ids.insert(uid))
                && ids.len() <= MAX_RECORDS
                && (ids.is_empty() || self.id > 0)
                && self
                    .active_mission
                    .map_or(true, |id| self.active_missions.contains(&id)),
            "invalid BN mission history or selected mission"
        );
        ids.clear();
        ensure!(
            self.followers.len() <= MAX_RECORDS
                && self
                    .followers
                    .iter()
                    .all(|&id| id > 0 && id != self.id && ids.insert(id)),
            "invalid BN follower list"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Contact {
    missions: Vec<i32>,
    missions_assigned: Vec<i32>,
    mission_selected: Option<i32>,
    skill: String,
    style: String,
    opinion: Opinion,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Opinion {
    trust: i32,
    fear: i32,
    value: i32,
    anger: i32,
}

#[derive(Clone, Debug, Deserialize)]
struct RawRecord {
    uid: i32,
    status: String,
    player_id: i32,
    #[serde(flatten)]
    terms: Terms,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Terms {
    type_id: String,
    npc_id: i32,
    deadline: i64,
    value: Option<u32>,
    item_id: Option<String>,
    item_count: Option<u32>,
    target: Option<[i32; 3]>,
    #[serde(default)]
    dimension_id: String,
    #[serde(default)]
    step: i32,
    follow_up: Option<String>,
    monster_type: Option<String>,
    monster_species: Option<String>,
    monster_kill_goal: Option<u32>,
    kill_count_to_reach: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    status: QuestStatus,
    terms: Terms,
    prior_kills: u32,
    read_only: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world) struct Journal {
    avatar: Avatar,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    dialogue: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    npc_dialogue: BTreeMap<i32, BTreeMap<String, String>>,
    contacts: BTreeMap<i32, Contact>,
    factions: BTreeMap<String, Reputation>,
    records: BTreeMap<i32, Record>,
    start: i64,
    turn: u32,
}

fn dialogue(actor: &Value) -> Result<BTreeMap<String, String>> {
    let mut result = BTreeMap::new();
    if let Some(values) = actor.get("values") {
        for (key, value) in values.as_object().context("invalid BN actor values")? {
            if key.starts_with("npctalk_var_") {
                result.insert(key.clone(), String::deserialize(value)?);
            }
        }
    }
    validate_dialogue(&result)?;
    Ok(result)
}

fn validate_dialogue(values: &BTreeMap<String, String>) -> Result<()> {
    ensure!(
        values.len() <= MAX_RECORDS
            && values.iter().all(|(k, v)| k.starts_with("npctalk_var_")
                && valid_id(k)
                && v.len() <= 4096
                && !v.chars().any(char::is_control)),
        "invalid BN dialogue variables"
    );
    Ok(())
}

use crate::community::events::local_goal;

impl Record {
    fn remaining(&self, journal: &Journal) -> Option<u64> {
        (self.terms.deadline != journal.start)
            .then(|| self.terms.deadline.saturating_sub(i64::from(journal.turn)) as u64)
    }

    fn reason(&self, journal: &Journal, def: Option<&MissionDefinition>) -> Option<&'static str> {
        use QuestStatus::*;
        if matches!(self.status, Completed | Failed) {
            return Some("history");
        }
        let t = &self.terms;
        if !journal.contacts.contains_key(&t.npc_id) {
            return Some("giver outside imported area");
        }
        if !t.dimension_id.is_empty() || t.target.is_some_and(|v| v != [i32::MIN; 3]) || t.step != 0
        {
            return Some("world target or scripted progress");
        }
        let Some(def) = def.filter(|d| local_goal(&d.goal)) else {
            return Some("unsupported objective");
        };
        if self.status == Active {
            if t.deadline != journal.start && t.deadline < i64::from(journal.turn) {
                return Some("expired deadline");
            }
            match (def.deadline_days, self.remaining(journal)) {
                (None, None) => {}
                (Some([_, high]), Some(seconds)) if seconds <= u64::from(high) * 86400 => {}
                _ => return Some("inconsistent deadline"),
            }
        }
        let valid_goal = match &def.goal {
            Goal::Item { item, count } => {
                t.item_id.as_ref().map_or(true, |id| id == item)
                    && t.item_count.map_or(true, |n| n == *count)
            }
            Goal::ItemGroup { count, .. } => t.item_count.map_or(true, |n| n == *count),
            Goal::KillType(id) => t.monster_type.as_ref() == Some(id),
            Goal::KillSpecies(id) => t.monster_species.as_ref() == Some(id),
            _ => true,
        };
        if !valid_goal
            || t.value.is_some_and(|v| v != def.value)
            || (def.kills > 0
                && (t.monster_kill_goal != Some(def.kills)
                    || (self.status == Active
                        && t.kill_count_to_reach.unwrap_or_default() < def.kills)))
        {
            return Some("changed objective or reward");
        }
        None
    }
}

impl Journal {
    pub(in crate::world::bn_save) fn read(root: &Value, turn: u32) -> Result<Self> {
        let mut avatar = Avatar::deserialize(&root["player"])?;
        avatar.active_mission = avatar.active_mission.filter(|&id| id != -1);
        avatar.validate()?;
        let start = root.get("calendar_start").map_or(Ok(0), i64::deserialize)?;
        ensure!(start <= i64::from(turn), "invalid BN calendar start");
        Ok(Self {
            avatar,
            dialogue: dialogue(&root["player"])?,
            start,
            turn,
            ..Self::default()
        })
    }

    pub(super) fn contact(&mut self, id: i32, npc: &Value) -> Result<()> {
        let mut c = Contact::deserialize(&npc["chatbin"])?;
        let values = dialogue(npc)?;
        if !values.is_empty() {
            self.npc_dialogue.insert(id, values);
        }
        c.mission_selected = c.mission_selected.filter(|&uid| uid != -1);
        c.opinion = npc
            .get("op_of_u")
            .map(Opinion::deserialize)
            .transpose()?
            .unwrap_or_default();
        ensure!(
            self.contacts.insert(id, c).is_none(),
            "duplicate BN mission giver"
        );
        Ok(())
    }

    fn requested(&self) -> Result<BTreeMap<i32, (QuestStatus, Option<i32>)>> {
        let mut wanted = self
            .avatar
            .history()
            .map(|(uid, status)| (uid, (status, None)))
            .collect::<BTreeMap<_, _>>();
        let mut referenced = HashSet::new();
        for (&giver, c) in &self.contacts {
            ensure!(
                c.missions
                    .iter()
                    .chain(&c.missions_assigned)
                    .all(|&uid| uid > 0 && referenced.insert(uid))
                    && referenced.len() <= MAX_RECORDS
                    && c.mission_selected.map_or(true, |uid| uid > 0),
                "duplicate or invalid BN conversation mission"
            );
            ensure!(
                [&c.skill, &c.style]
                    .into_iter()
                    .all(|s| s.is_empty() || valid_id(s)),
                "invalid BN training topic"
            );
            for &uid in &c.missions {
                ensure!(
                    uid > 0
                        && wanted
                            .insert(uid, (QuestStatus::Offered, Some(giver)))
                            .is_none(),
                    "duplicate BN mission offer"
                );
            }
            for &uid in &c.missions_assigned {
                if let Some((status, owner)) = wanted.get_mut(&uid) {
                    ensure!(
                        *status != QuestStatus::Offered && owner.replace(giver).is_none(),
                        "conflicting BN mission giver"
                    );
                }
            }
        }
        ensure!(wanted.len() <= MAX_RECORDS, "too many BN missions");
        Ok(wanted)
    }

    pub(super) fn resolve(
        &mut self,
        source: &mut Source,
        body: &Value,
        inv: &mut Inventory<'_>,
    ) -> Result<()> {
        let mut wanted = self.requested()?;
        if self
            .avatar
            .followers
            .iter()
            .any(|id| !self.contacts.contains_key(id))
        {
            inv.warnings.insert(
                "Followers outside the imported area are recorded but cannot accompany you.".into(),
            );
        }
        let Some(bytes) = source.read("master.gsav")? else {
            ensure!(
                wanted.is_empty(),
                "missing BN master.gsav for assigned missions"
            );
            return Ok(());
        };
        let master: Value = decode(&bytes)?;
        if let Some(rows) = master.get("factions") {
            for row in rows.as_array().context("invalid BN factions")? {
                let id = row["id"]
                    .as_str()
                    .filter(|s| valid_id(s))
                    .context("invalid BN faction")?;
                if row["known_by_u"] != true {
                    continue;
                }
                let standing = Reputation {
                    likes: i16::deserialize(&row["likes_u"])?,
                    respect: i16::deserialize(&row["respects_u"])?,
                };
                ensure!(
                    self.factions.insert(id.to_owned(), standing).is_none(),
                    "duplicate BN faction"
                );
            }
        }
        let catalog = inv.data.community_catalog()?;
        let mut seen = HashSet::new();
        let kills = body["kill_tracker"]
            .get("kills")
            .map(BTreeMap::<String, u32>::deserialize)
            .transpose()?
            .unwrap_or_default();
        for row in master["active_missions"]
            .as_array()
            .context("invalid BN master missions")?
        {
            let uid = i32::deserialize(&row["uid"])?;
            ensure!(seen.insert(uid), "duplicate BN mission id");
            let Some((status, giver)) = wanted.remove(&uid) else {
                continue;
            };
            let raw = RawRecord::deserialize(row)?;
            use QuestStatus::*;
            let expected = match status {
                Active => "in_progress",
                Completed => "success",
                Failed => "failure",
                Offered => "yet_to_start",
            };
            ensure!(
                raw.uid == uid
                    && raw.status == expected
                    && raw.player_id
                        == if status == Offered {
                            -1
                        } else {
                            self.avatar.id
                        }
                    && giver.map_or(true, |id| id == raw.terms.npc_id),
                "invalid BN mission assignment"
            );
            let mut record = Record {
                status,
                terms: raw.terms,
                prior_kills: 0,
                read_only: None,
            };
            let def = catalog.missions().get(&record.terms.type_id);
            if let Some(reason) = record.reason(self, def) {
                record.read_only = Some(reason.into());
                if reason != "history" {
                    inv.warnings
                        .insert(format!("BN missions kept as records only ({reason})."));
                }
            } else if let Some(d) = def {
                if d.followup.is_some() {
                    inv.warnings.insert(
                        "BN follow-ups requiring new world targets are unavailable.".into(),
                    );
                }
                if status == Active && d.kills != 0 {
                    let total = kills
                        .iter()
                        .filter(|(id, _)| match &d.goal {
                            Goal::KillType(kind) => *id == kind,
                            Goal::KillSpecies(species) => inv
                                .data
                                .monster_definition(id)
                                .is_some_and(|m| m.species.contains(species)),
                            _ => false,
                        })
                        .fold(0u32, |n, (_, count)| n.saturating_add(*count));
                    let target = record
                        .terms
                        .kill_count_to_reach
                        .context("missing BN kill target")?;
                    record.prior_kills = total.saturating_sub(target - d.kills).min(d.kills);
                }
            }
            self.records.insert(uid, record);
        }
        ensure!(wanted.is_empty(), "unknown BN mission id");
        if self.records.values().any(|row| row.read_only.is_none()) {
            inv.warnings.insert("Local missions use CRT item, skill, time and kill checks. Some BN scripts, including map changes, traits and animal rewards, are unavailable.".into());
        }
        for (&giver, contact) in &mut self.contacts {
            if contact.mission_selected.is_some_and(|uid| {
                !self
                    .records
                    .get(&uid)
                    .is_some_and(|r| r.terms.npc_id == giver)
            }) {
                contact.mission_selected = None;
                inv.warnings
                    .insert("Unavailable NPC conversation selections were cleared.".into());
            }
            if contact
                .missions_assigned
                .iter()
                .any(|uid| !self.records.contains_key(uid))
            {
                inv.warnings.insert(
                    "NPC assignments outside this survivor's journal are not playable.".into(),
                );
            }
        }
        Ok(())
    }

    pub(in crate::world::bn_save) fn validate(&self, save: &BnSave) -> Result<()> {
        self.avatar.validate()?;
        validate_dialogue(&self.dialogue)?;
        for (id, values) in &self.npc_dialogue {
            ensure!(
                self.contacts.contains_key(id) && !values.is_empty(),
                "invalid BN dialogue owner"
            );
            validate_dialogue(values)?;
        }
        ensure!(
            self.turn == save.turn
                && self.start <= i64::from(self.turn)
                && self.factions.len() <= MAX_RECORDS
                && self.factions.keys().all(|id| valid_id(id)),
            "invalid BN journal"
        );
        let ids = save
            .native_areas()
            .flat_map(|a| a.actors.residents.iter().map(|n| n.id))
            .collect::<BTreeSet<_>>();
        ensure!(
            ids.iter().eq(self.contacts.keys()),
            "invalid BN contact list"
        );
        if !save.has_world() {
            ensure!(
                self.records.is_empty() && self.factions.is_empty(),
                "unexpected BN world mission data"
            );
            return Ok(());
        }
        let wanted = self.requested()?;
        for (&id, contact) in &self.contacts {
            ensure!(
                contact.mission_selected.map_or(true, |uid| self
                    .records
                    .get(&uid)
                    .is_some_and(|r| r.terms.npc_id == id)),
                "invalid BN conversation selection"
            );
        }
        ensure!(
            wanted.len() == self.records.len(),
            "invalid BN mission count"
        );
        for (uid, (status, giver)) in wanted {
            let row = self
                .records
                .get(&uid)
                .context("missing BN mission record")?;
            let t = &row.terms;
            ensure!(
                row.status == status
                    && giver.map_or(true, |id| id == t.npc_id)
                    && valid_id(&t.type_id)
                    && (t.dimension_id.is_empty() || valid_id(&t.dimension_id))
                    && [
                        &t.item_id,
                        &t.follow_up,
                        &t.monster_type,
                        &t.monster_species
                    ]
                    .into_iter()
                    .flatten()
                    .all(|s| s.is_empty() || valid_id(s))
                    && row.read_only.as_ref().map_or(true, |s| valid_id(s))
                    && (row.prior_kills == 0
                        || (status == QuestStatus::Active && row.read_only.is_none())),
                "invalid BN mission record"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn check_catalog(&self, catalog: &Catalog) -> Result<()> {
        let rules = catalog.community_catalog()?;
        for row in self.records.values() {
            let def = rules.missions().get(&row.terms.type_id);
            ensure!(
                row.read_only.as_deref() == row.reason(self, def)
                    && row.prior_kills <= def.map_or(0, |d| d.kills),
                "changed BN mission eligibility"
            );
        }
        Ok(())
    }

    pub(in crate::world) fn factions(&self) -> &BTreeMap<String, Reputation> {
        &self.factions
    }

    pub(in crate::world) fn relationship(&self, id: i32) -> NativeContact {
        let o = &self.contacts[&id].opinion;
        let mut contact = NativeContact {
            follower: self.avatar.followers.contains(&id),
            trust: o.trust,
            fear: o.fear,
            value: o.value,
            anger: o.anger,
            completed: 0,
            failed: 0,
            unavailable: 0,
        };
        for r in self
            .records
            .values()
            .filter(|r| r.terms.npc_id == id && r.read_only.is_some())
        {
            match r.status {
                QuestStatus::Completed => contact.completed += 1,
                QuestStatus::Failed => contact.failed += 1,
                _ => contact.unavailable += 1,
            }
        }
        contact
    }
    pub(in crate::world) fn quests(&self, id: i32) -> Vec<Quest> {
        let c = &self.contacts[&id];
        let mut jobs = self
            .avatar
            .active_missions
            .iter()
            .chain(&c.missions)
            .filter_map(|&uid| {
                let r = self.records.get(&uid)?;
                if r.terms.npc_id != id || r.read_only.is_some() {
                    return None;
                }
                let active = r.status == QuestStatus::Active;
                Some(Quest {
                    native_uid: Some(uid),
                    id: r.terms.type_id.clone(),
                    status: r.status,
                    kills: r.prior_kills,
                    deadline: if active {
                        r.remaining(self).map(|t| t * u64::from(MOVES_PER_TURN))
                    } else {
                        None
                    },
                    accepted_at: active.then_some(0),
                    evidence: None,
                })
            })
            .collect::<Vec<_>>();
        jobs.sort_by_key(|q| {
            (
                q.status == QuestStatus::Offered,
                q.native_uid != self.avatar.active_mission,
                q.native_uid != c.mission_selected,
            )
        });
        jobs
    }

    pub(super) fn active_count(&self) -> usize {
        self.records
            .values()
            .filter(|r| r.status == QuestStatus::Active && r.read_only.is_none())
            .count()
    }
}

impl BnSave {
    pub(in crate::world) fn mission_origin(&self) -> Option<crate::community::events::Origin> {
        let journal = self.missions.as_ref()?;
        let mut origin = crate::community::events::Origin {
            player: journal.dialogue.clone(),
            ..Default::default()
        };
        for (id, values) in &journal.npc_dialogue {
            origin
                .residents
                .insert(format!("bn_resident_{id}"), values.clone());
        }
        for (&uid, row) in &journal.records {
            let t = &row.terms;
            if let Some(next) = &t.follow_up {
                origin.followups.insert(uid, next.clone());
            }
            origin
                .reserved
                .entry(format!("bn_resident_{}", t.npc_id))
                .or_default()
                .insert(t.type_id.clone());
        }
        Some(origin)
    }

    pub fn includes_missions(&self) -> bool {
        self.missions.is_some()
    }

    /// Read-only source history stays separate from the live quests under
    /// each NPC. Character-only imports have no master file to join.
    pub fn mission_info(&self) -> Option<Value> {
        self.missions.as_ref().map(|j| serde_json::json!(j))
    }
}
