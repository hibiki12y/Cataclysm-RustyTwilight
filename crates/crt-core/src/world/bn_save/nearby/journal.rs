//! A mission type can occur more than once, even for the same resident.
//! The avatar owns the history. The overmap owns the offers, and master.gsav
//! owns the identity and terms of each mission instance.
mod cities;
mod factions;
mod targets;
use super::{actors::decode, valid_id, BnSave, Source};
use crate::{
    community::{
        Goal, MissionDefinition, NativeContact, NativeReport, Quest, QuestStatus, Reputation,
    },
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
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    walking: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    legacy_ally: bool,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target_npc_id: Option<i32>,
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
    // mission::serialize writes -1 when no counter is in use.
    monster_kill_goal: Option<i32>,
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    faction_records: BTreeMap<String, factions::FactionState>,
    records: BTreeMap<i32, Record>,
    // Absent in older saves, which retain the former read-only policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source_kills: Option<BTreeMap<String, u32>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_targets: bool,
    // Older worlds only recognized the avatar's original location.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_mission_world: bool,
    // Earlier imports retained unassigned trackers as read-only history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_tracker: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_horde: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_animals: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_packs: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_city: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_dogs: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    native_carriers: bool,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    evolution: Option<super::super::NativeEvolution>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cities: Vec<cities::City>,
    // Preserve the next unused id, including jobs outside the imported area.
    // The first value beyond i32::MAX means all positive IDs were reserved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_mission_id: Option<u32>,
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
    /// BN game/mission.cpp uses step_complete(1) for these goals and
    /// ordinarily redirects the marker to the original mission giver.
    /// No generic step flag can replace a hand-in or a kill counter.
    fn report(
        &self,
        uid: i32,
        def: &MissionDefinition,
        save: &BnSave,
        journal: &Journal,
    ) -> Option<NativeReport> {
        let t = &self.terms;
        let target = t.target.filter(|&p| p != [i32::MIN; 3]);
        let player = save.position()?;
        match def.native_goal.as_str() {
            "MGOAL_TALK_TO_NPC"
            | "MGOAL_ASSASSINATE"
            | "MGOAL_KILL_MONSTER"
            | "MGOAL_KILL_NEMESIS"
            | "MGOAL_KILL_MONSTERS"
            | "MGOAL_COMPUTER_TOGGLE"
                if t.step == 1 =>
            {
                if def.native_goal == "MGOAL_KILL_MONSTERS" && t.monster_kill_goal != Some(0) {
                    return None;
                }
                if let Some(at) = target.filter(|_| def.native_goal != "MGOAL_KILL_NEMESIS") {
                    let giver = save.native_areas().find_map(|a| {
                        let pos = a
                            .actors
                            .residents
                            .iter()
                            .find(|r| r.id == t.npc_id)?
                            .position;
                        Some([
                            a.origin[0].checked_add(i32::from(pos.x))?,
                            a.origin[1].checked_add(i32::from(pos.y))?,
                            a.origin[2],
                        ])
                    })?;
                    if !NativeReport::Tile(at).at(giver) {
                        return None;
                    }
                }
                Some(NativeReport::Step)
            }
            "MGOAL_GO_TO" | "MGOAL_GO_TO_TYPE" if journal.native_mission_world && t.step == 0 => {
                Self::visit(def, save, target)
            }
            "MGOAL_GO_TO" if t.step == 0 => {
                let proof = NativeReport::Near(target?);
                proof.at(player).then_some(proof)
            }
            "MGOAL_GO_TO_TYPE" if t.step == 0 => {
                let Goal::Visit(wanted) = &def.goal else {
                    return None;
                };
                let terrain = save.world_terrain(save.nearby.as_ref()?.local(player)?)?;
                let matched = targets::matches_terrain(terrain, wanted);
                let [x, y, z] = player;
                matched.then_some(NativeReport::Tile([x.div_euclid(24), y.div_euclid(24), z]))
            }
            _ if journal.native_targets && t.step == 0 => self
                .target(uid, def, save, journal.native_animals)
                .map(NativeReport::Target),
            _ => None,
        }
    }

    fn kills(&self, journal: &Journal, d: &MissionDefinition, data: &Catalog) -> Result<u32> {
        if self.status != QuestStatus::Active || d.kills == 0 {
            return Ok(0);
        }
        let kills = journal
            .source_kills
            .as_ref()
            .context("missing BN kill tracker")?;
        let total = kills
            .iter()
            .filter(|(id, _)| match &d.goal {
                Goal::KillType(kind) => *id == kind,
                Goal::KillSpecies(species) => data
                    .monster_definition(id)
                    .is_some_and(|m| m.species.contains(species)),
                _ => false,
            })
            .try_fold(0u32, |n, (_, count)| n.checked_add(*count))
            .context("BN kill total out of range")?;
        let initial = self
            .terms
            .kill_count_to_reach
            .and_then(|t| t.checked_sub(d.kills))
            .context("invalid BN kill target")?;
        Ok(total
            .checked_sub(initial)
            .context("BN kill tracker precedes assignment")?
            .min(d.kills))
    }

    fn remaining(&self, journal: &Journal) -> Option<u64> {
        (self.terms.deadline != journal.start)
            .then(|| self.terms.deadline.saturating_sub(i64::from(journal.turn)) as u64)
    }

    fn reason(
        &self,
        uid: i32,
        journal: &Journal,
        def: Option<&MissionDefinition>,
        save: &BnSave,
    ) -> Option<&'static str> {
        use QuestStatus::*;
        if matches!(self.status, Completed | Failed) {
            return Some("history");
        }
        let t = &self.terms;
        if !journal.contacts.contains_key(&t.npc_id) {
            return Some("giver outside imported area");
        }
        let targeted = t.target.is_some_and(|v| v != [i32::MIN; 3]) || t.step != 0;
        if !t.dimension_id.is_empty() || (targeted && journal.source_kills.is_none()) {
            return Some("world target or scripted progress");
        }
        let Some(def) = def else {
            return Some("unsupported objective");
        };
        // These offers acquire targets only on acceptance. Existing
        // destinations and assigned jobs still require the ordinary proof.
        let reservable = match (t.type_id.as_str(), def.native_goal.as_str()) {
            ("MISSION_RECRUIT_TRACKER", "MGOAL_RECRUIT_NPC")
            | ("MISSION_KILL_HORDE_MASTER", "MGOAL_KILL_MONSTER") => journal.native_tracker,
            ("MISSION_ISHERWOOD_JESSE_1" | "MISSION_ISHERWOOD_JESSE_2", "MGOAL_KILL_MONSTER")
            | ("MISSION_ISHERWOOD_CLAIRE_3", "MGOAL_FIND_MONSTER") => journal.native_packs,
            ("MISSION_RESCUE_DOG", "MGOAL_FIND_MONSTER")
            | ("MISSION_KILL_ZOMBIE_MOM", "MGOAL_KILL_MONSTER") => journal.native_city,
            _ => false,
        };
        let reserved = reservable
            && self.status == Offered
            && !targeted
            && matches!(t.target_npc_id, None | Some(-1))
            && journal.contacts[&t.npc_id].missions.contains(&uid);
        if !reserved && (targeted || !local_goal(&def.goal)) {
            let assigned = journal.contacts[&t.npc_id].missions_assigned.contains(&uid);
            let local = match &def.goal {
                Goal::Item { item, count } => {
                    def.native_goal == "MGOAL_FIND_ITEM"
                        && t.item_id.as_ref() == Some(item)
                        && t.item_count == Some(*count)
                        && (0..=1).contains(&t.step)
                }
                Goal::ItemGroup { count, .. } => {
                    t.item_count == Some(*count) && (0..=1).contains(&t.step)
                }
                Goal::KillType(_) | Goal::KillSpecies(_) => t.step == 0,
                _ => false,
            };
            if journal.source_kills.is_none()
                || !assigned
                || self.status != Active
                || (!local && self.report(uid, def, save, journal).is_none())
            {
                return Some(if targeted {
                    "world target or scripted progress"
                } else {
                    "unsupported objective"
                });
            }
        }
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
            || t.monster_kill_goal.is_some_and(|n| n < -1)
            || (journal.source_kills.is_some()
                && t.kill_count_to_reach.is_some_and(|n| n > i32::MAX as u32))
            || t.value.is_some_and(|v| v != def.value)
            || (def.kills > 0
                && (t.monster_kill_goal.and_then(|n| u32::try_from(n).ok()) != Some(def.kills)
                    || (self.status == Active
                        && t.kill_count_to_reach.unwrap_or_default() < def.kills)))
        {
            return Some("changed objective or reward");
        }
        None
    }
}

impl Journal {
    fn validate_kills(&self) -> Result<()> {
        if let Some(kills) = &self.source_kills {
            ensure!(
                kills.len() <= MAX_RECORDS
                    && kills
                        .iter()
                        .all(|(id, n)| valid_id(id) && *n <= i32::MAX as u32),
                "invalid BN kill tracker"
            );
        }
        Ok(())
    }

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

    pub(super) fn is_follower(&self, id: i32) -> bool {
        self.avatar.followers.contains(&id)
    }

    pub(super) fn gives_active_mission(&self, chatbin: &Value) -> bool {
        let Some(assigned) = chatbin.get("missions_assigned").and_then(Value::as_array) else {
            return false;
        };
        assigned.iter().filter_map(Value::as_i64).any(|uid| {
            i32::try_from(uid).is_ok_and(|uid| {
                uid > 0
                    && (self.avatar.active_mission == Some(uid)
                        || self.avatar.active_missions.contains(&uid))
            })
        })
    }

    pub(super) fn contact(&mut self, id: i32, npc: &Value) -> Result<()> {
        let mut c = Contact::deserialize(&npc["chatbin"])?;
        // BN upgrades old followers on load. With the modern faction API
        // FOLLOW, LEAD and WAIT can instead indicate a temporary escort.
        c.walking = matches!(npc["attitude"].as_i64(), Some(3 | 5 | 6));
        c.legacy_ally = npc["faction_api_ver"].as_i64().unwrap_or(0) < 2
            && (c.walking
                || matches!(npc["mission"].as_i64(), Some(6 | 9 | 10))
                || npc["comp_mission_id"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty()));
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
        data: &Catalog,
        save: &BnSave,
        warnings: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut wanted = self.requested()?;
        if self
            .avatar
            .followers
            .iter()
            .any(|id| !self.contacts.contains_key(id))
        {
            warnings.insert(
                "Followers outside the imported area are recorded but cannot accompany you.".into(),
            );
        }
        let kills = body["kill_tracker"]
            .get("kills")
            .map(BTreeMap::<String, u32>::deserialize)
            .transpose()?
            .unwrap_or_default();
        self.source_kills = Some(kills);
        self.native_targets = true;
        self.native_mission_world = true;
        self.native_tracker = true;
        self.native_horde = true;
        self.native_animals = true;
        self.native_packs = true;
        self.native_city = true;
        self.native_dogs = true;
        self.native_carriers = true;
        let reserved = self
            .contacts
            .values()
            .flat_map(|c| &c.missions_assigned)
            .copied()
            .max()
            .unwrap_or(0)
            .max(0) as u32
            + 1;
        self.next_mission_id = Some(reserved);
        self.validate_kills()?;
        let world_options = source.read("worldoptions.json")?;
        let clock = self.evolution.insert(super::super::NativeEvolution::read(
            self.turn,
            self.start,
            world_options.as_deref(),
        )?);
        if save.in_wave(crate::world::gates::B_WORLD_OPTIONS) {
            let season = body["initial_season"].as_u64().unwrap_or(0).min(3) as u8;
            let (options, notices) = super::super::NativeOptions::read(
                data.options(),
                world_options.as_deref(),
                season,
            )?;
            clock.options = options;
            let mut notices = notices;
            if save.in_wave(crate::world::gates::NPC_RANDOM) {
                clock.options.random_npcs = super::super::NativeOptions::random_npcs(
                    data.options(),
                    world_options.as_deref(),
                )?;
                notices.retain(|n| !n.contains(" RANDOM_NPC ") && !n.contains(" NPC_DENSITY "));
            }
            warnings.extend(notices);
            if save.in_wave(crate::world::gates::SM_EXERCISE) {
                clock.options.rust = super::super::NativeOptions::skill_rust(
                    data.options(),
                    world_options.as_deref(),
                )?;
            }
        }
        let Some(bytes) = source.read_region("master.gsav")? else {
            ensure!(
                wanted.is_empty(),
                "missing BN master.gsav for assigned missions"
            );
            return Ok(());
        };
        let (version, mut master) = decode(&bytes)?;
        crate::world::bn_save::version::master(&mut master, version, &body["player"]);
        if let Some(offset) = master.get("evolution_day_offset") {
            clock.day_offset = i32::deserialize(offset)?.clamp(-3650, 3650);
        }
        let mut next = master
            .get("next_mission_id")
            .map(i32::deserialize)
            .transpose()?
            .unwrap_or(1)
            .max(1) as u32;
        let catalog = data.community_catalog()?;
        let keep_faction_records =
            crate::Wave::CURRENT.reaches(crate::world::gates::B_FACTION_RECORDS);
        if let Some(rows) = master.get("factions") {
            let rows = rows.as_array().context("invalid BN factions")?;
            let mut known: BTreeSet<String> = catalog.factions().keys().cloned().collect();
            for row in rows {
                if let Some(id) = row["id"].as_str().filter(|s| valid_id(s)) {
                    known.insert(id.to_owned());
                }
            }
            for row in rows {
                let id = row["id"]
                    .as_str()
                    .filter(|s| valid_id(s))
                    .context("invalid BN faction")?;
                // Even an undiscovered faction such as no_faction earns
                // standing on reports. A dynamic solo faction still needs
                // a known record and a matching resident to be imported.
                if row["known_by_u"] != true && !catalog.factions().contains_key(id) {
                    continue;
                }
                let standing = Reputation {
                    likes: i16::deserialize(&row["likes_u"])?,
                    respect: i16::deserialize(&row["respects_u"])?,
                    power: row.get("power").map(i32::deserialize).transpose()?,
                };
                ensure!(
                    self.factions.insert(id.to_owned(), standing).is_none(),
                    "duplicate BN faction"
                );
                if keep_faction_records {
                    if let Some(state) = factions::read(row, &known, warnings)? {
                        self.faction_records.insert(id.to_owned(), state);
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        for row in master["active_missions"]
            .as_array()
            .context("invalid BN master missions")?
        {
            let uid = i32::deserialize(&row["uid"])?;
            ensure!(seen.insert(uid), "duplicate BN mission id");
            // A missing or stale counter must never reuse a foreign UID.
            next = next.max(uid.max(0) as u32 + 1);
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
            if let Some(reason) = record.reason(uid, self, def, save) {
                record.read_only = Some(reason.into());
                if reason != "history" {
                    warnings.insert(format!("BN missions kept as records only ({reason})."));
                }
            } else if let Some(d) = def {
                if record
                    .terms
                    .follow_up
                    .as_ref()
                    .or(d.followup.as_ref())
                    .is_some_and(|id| id != "MISSION_NULL")
                {
                    warnings.insert(
                        "BN follow-ups require a supported objective and the saved items or locations it uses.".into(),
                    );
                }
                if status == Active && d.kills != 0 {
                    record.prior_kills = record.kills(self, d, data)?;
                }
            }
            self.records.insert(uid, record);
        }
        ensure!(wanted.is_empty(), "unknown BN mission id");
        self.next_mission_id = Some(next.max(reserved));
        if self.records.values().any(|row| row.read_only.is_none()) {
            warnings.insert("Local missions use CRT item, skill, time and kill checks. Some BN scripts, including map changes, traits and animal rewards, are unavailable.".into());
        }
        for (&giver, contact) in &mut self.contacts {
            if contact.mission_selected.is_some_and(|uid| {
                !self
                    .records
                    .get(&uid)
                    .is_some_and(|r| r.terms.npc_id == giver)
            }) {
                contact.mission_selected = None;
                warnings.insert("Unavailable NPC conversation selections were cleared.".into());
            }
            if contact
                .missions_assigned
                .iter()
                .any(|uid| !self.records.contains_key(uid))
            {
                warnings.insert(
                    "NPC assignments outside this survivor's journal are not playable.".into(),
                );
            }
        }
        Ok(())
    }

    pub(in crate::world::bn_save) fn validate(&self, save: &BnSave) -> Result<()> {
        self.avatar.validate()?;
        self.validate_cities(save)?;
        if let Some(clock) = self.evolution {
            ensure!(
                self.native_carriers
                    && clock.valid(self.turn, self.start)
                    && (save.in_wave(crate::world::gates::B_WORLD_OPTIONS)
                        || clock.options.is_default())
                    && (save.in_wave(crate::world::gates::NPC_RANDOM)
                        || clock.options.random_npcs.is_none()),
                "invalid BN evolution rules or baseline"
            );
        }
        ensure!(
            self.native_dogs
                || save
                    .native_areas()
                    .flat_map(|a| &a.actors.states)
                    .all(|m| !m.archived && !m.docile && !m.stay),
            "unexpected archived or trained animal in older import"
        );
        ensure!(
            self.native_dogs
                || save
                    .native_areas()
                    .all(|area| area.chunks.iter().all(|c| c.sky.is_none())),
            "unexpected BN daylight in older import"
        );
        if let Some(next) = self.next_mission_id {
            ensure!(
                self.native_targets
                    && (1..=i32::MAX as u32 + 1).contains(&next)
                    && self
                        .records
                        .keys()
                        .chain(self.contacts.values().flat_map(|c| &c.missions_assigned))
                        .all(|&uid| uid > 0 && (uid as u32) < next),
                "invalid BN mission id counter"
            );
        }
        ensure!(
            !self.native_carriers || self.native_dogs,
            "missing BN native carriers baseline"
        );
        ensure!(
            !self.native_dogs || self.native_city,
            "missing BN native dogs baseline"
        );
        ensure!(
            !self.native_city || self.native_packs,
            "missing BN native city baseline"
        );
        ensure!(
            !self.native_packs || self.native_animals,
            "missing BN native packs baseline"
        );
        ensure!(
            !self.native_animals || self.native_horde,
            "missing BN animal mission baseline"
        );
        ensure!(
            !self.native_horde || self.native_tracker,
            "missing BN horde mission baseline"
        );
        ensure!(
            !self.native_tracker || (self.native_mission_world && self.next_mission_id.is_some()),
            "missing BN recruitment baseline"
        );
        ensure!(
            !self.native_mission_world || self.native_targets,
            "missing BN mission world baseline"
        );
        ensure!(
            !self.native_targets || self.source_kills.is_some(),
            "missing native target baseline"
        );
        self.validate_kills()?;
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
                && self.factions.keys().all(|id| valid_id(id))
                && (self.faction_records.is_empty()
                    || (save.in_wave(crate::world::gates::B_FACTION_RECORDS)
                        && self.faction_records.len() <= MAX_RECORDS
                        && self
                            .faction_records
                            .iter()
                            .all(|(id, s)| self.factions.contains_key(id) && factions::valid(s)))),
            "invalid BN journal"
        );
        ensure!(
            save.in_wave(crate::world::gates::NPC_DISTANT_FOLLOWERS)
                || save.absent_residents().next().is_none(),
            "unexpected absent BN residents in older import"
        );
        let ids = save
            .native_areas()
            .flat_map(|a| a.actors.residents.iter().map(|n| n.id))
            .chain(save.absent_residents().map(|a| a.resident.id))
            .collect::<BTreeSet<_>>();
        ensure!(
            ids.iter().eq(self.contacts.keys()),
            "invalid BN contact list"
        );
        if !save.has_world() {
            ensure!(
                self.records.is_empty() && self.factions.is_empty() && self.source_kills.is_none(),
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

    pub(in crate::world) fn check_catalog(
        &self,
        catalog: &Catalog,
        save: &BnSave,
    ) -> Result<Vec<(i32, &str, NativeReport)>> {
        let rules = catalog.community_catalog()?;
        let mut reports = Vec::new();
        for (&uid, row) in &self.records {
            let def = rules.missions().get(&row.terms.type_id);
            ensure!(
                row.read_only.as_deref() == row.reason(uid, self, def, save)
                    && row.prior_kills <= def.map_or(0, |d| d.kills),
                "changed BN mission eligibility"
            );
            if self.source_kills.is_some() && row.read_only.is_none() {
                let d = def.context("unknown BN mission")?;
                ensure!(
                    row.prior_kills == row.kills(self, d, catalog)?,
                    "changed BN kill progress"
                );
                if let Some(report) = row.report(uid, d, save, self) {
                    reports.push((uid, row.terms.type_id.as_str(), report));
                }
            }
        }
        Ok(reports)
    }

    pub(in crate::world) fn factions(&self) -> &BTreeMap<String, Reputation> {
        &self.factions
    }

    /// BN counts some residents of old saves as allies by what they do.
    pub(in crate::world) fn has_dialogue_vars(&self, id: i32) -> bool {
        self.npc_dialogue.contains_key(&id)
    }

    pub(in crate::world) fn legacy_ally(&self, id: i32) -> bool {
        self.contacts.get(&id).is_some_and(|c| c.legacy_ally)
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
                    followup_of: None,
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

    pub(in crate::world::bn_save) fn active_cat_job(&self, uid: i32) -> bool {
        self.records.get(&uid).is_some_and(|r| {
            r.status == QuestStatus::Active
                && r.terms.type_id == "MISSION_ISHERWOOD_CLAIRE_3"
                && r.read_only.is_none()
        })
    }

    pub(super) fn active_count(&self) -> usize {
        self.records
            .values()
            .filter(|r| r.status == QuestStatus::Active && r.read_only.is_none())
            .count()
    }
}

fn collect_items(item: &crate::character::StartingItem, found: &mut BTreeSet<String>) {
    if item.mission_uid.is_none() && item.container.is_none() {
        found.insert(item.id.clone());
    }
    for child in &item.contents {
        collect_items(child, found);
    }
}

impl BnSave {
    pub(in crate::world::bn_save) fn avatar_id(&self) -> Option<i32> {
        let id = self.missions.as_ref()?.avatar.id;
        (id > 0).then_some(id)
    }

    pub(in crate::world) fn companion_status(&self, template: &str) -> Option<(bool, bool)> {
        let id = template.strip_prefix("bn_resident_")?.parse::<i32>().ok()?;
        let c = self.missions.as_ref()?.contacts.get(&id)?;
        Some((c.legacy_ally, c.walking))
    }

    pub(in crate::world) fn mission_origin(&self) -> Option<crate::community::events::Origin> {
        let journal = self.missions.as_ref()?;
        let mut origin = crate::community::events::Origin {
            player: journal.dialogue.clone(),
            next_mission_id: journal.next_mission_id,
            ..Default::default()
        };
        if journal.next_mission_id.is_some() {
            // Only an existing, unassigned object can make a new retrieval
            // job playable. Nothing here runs mapgen or supplies its prize.
            for item in self.profile().items.iter().chain(
                self.native_areas()
                    .flat_map(|a| a.ground.iter().flat_map(|(_, s)| s)),
            ) {
                collect_items(item, &mut origin.found_items);
            }
            let doctors = self
                .native_areas()
                .flat_map(|a| &a.actors.residents)
                .chain(self.absent_residents().map(|a| &a.resident))
                .filter_map(|n| (n.class == "NC_DOCTOR").then_some(n.id))
                .collect::<BTreeSet<_>>();
            for (&uid, row) in &journal.records {
                let t = &row.terms;
                if t.type_id == "MISSION_GET_SOFTWARE"
                    && t.item_id.as_deref() == Some("software_medical")
                    && doctors.contains(&t.npc_id)
                {
                    origin.medical_software.insert(uid);
                }
            }
        }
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

    pub fn includes_native_evolution(&self) -> bool {
        self.native_evolution().is_some()
    }

    pub(in crate::world) fn native_evolution(&self) -> Option<super::super::NativeEvolution> {
        self.missions.as_ref()?.evolution
    }

    pub fn includes_native_carriers(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_carriers)
    }

    pub fn includes_native_dogs(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_dogs)
    }

    pub fn includes_native_city(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_city)
    }

    pub fn includes_native_packs(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_packs)
    }

    pub fn includes_native_animals(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_animals)
    }

    pub fn includes_native_horde(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_horde)
    }

    pub fn includes_native_tracker(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_tracker)
    }

    pub fn includes_native_mission_world(&self) -> bool {
        self.missions
            .as_ref()
            .is_some_and(|j| j.native_mission_world)
    }

    pub fn includes_native_followups(&self) -> bool {
        self.missions
            .as_ref()
            .is_some_and(|j| j.next_mission_id.is_some())
    }

    pub fn includes_native_targets(&self) -> bool {
        self.missions.as_ref().is_some_and(|j| j.native_targets)
    }

    pub fn includes_native_progress(&self) -> bool {
        self.missions
            .as_ref()
            .is_some_and(|j| j.source_kills.is_some())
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
