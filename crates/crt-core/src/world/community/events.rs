//! BN assignment and report hooks run inside the same staged operation as
//! the item exchange. The source journal is read only, including its uids.
pub(super) mod claims;
pub use claims::ClaimResult;
mod companion;
mod dave;
mod definition;
pub(super) mod horde;
mod private;
pub use private::{TrainingAccount, TrainingRequest};
mod lesson;
pub(super) use lesson::Enrollment;
pub use lesson::SkillLesson;
pub(super) mod payment;
mod pets;
pub use payment::VolunteerOpinion;
mod restore;
pub(super) use restore::RestoreFlags;
pub(super) mod standing;
pub(super) mod tracker;
pub(super) mod tuition;
pub(in crate::world) use pets::{Pet, PET_SLOT};
pub use standing::MissionOpinion;
pub(super) mod rewards;
use super::{
    CommunityCatalog, Duty, Goal, MissionDefinition, Npc, Objective, Quest, QuestStatus, World,
};
use crate::{fingerprint::Fingerprint, BnSave};
use anyhow::{bail, ensure, Context, Result};
pub use definition::MissionEvents;
use definition::{Change, Effect};
pub use rewards::{MissionRewards, ResidentRewards};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Values = BTreeMap<String, String>;

#[derive(Clone, Debug, Default, Serialize)]
pub(in crate::world) struct Origin {
    pub player: Values,
    pub residents: BTreeMap<String, Values>,
    pub followups: BTreeMap<i32, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_mission_id: Option<u32>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub found_items: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub medical_software: BTreeSet<i32>,
    pub reserved: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MissionVariables {
    pub player: Values,
    pub residents: BTreeMap<u32, Values>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_og_comm_freq: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EventState {
    rules: u64,
    pub(super) variables: MissionVariables,
    allies: BTreeSet<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    escorts: Option<BTreeSet<u32>>,
    history: Vec<Step>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_mission_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rewards: Option<MissionRewards>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    payments: Option<payment::Payments>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    standing: Option<standing::Standing>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lessons: Option<BTreeMap<u32, SkillLesson>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    taught_styles: Option<BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    spell_training: Option<lesson::SpellTraining>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    private: Option<private::PrivateTraining>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claims: Option<claims::Claims>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tracker: Option<tracker::Tracker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hordes: Option<horde::Book>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    packs: Option<BTreeMap<String, horde::Book>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    city_rules: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cat_rules: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contained_rules: Option<u64>,
    #[serde(
        default,
        deserialize_with = "crate::present",
        skip_serializing_if = "Option::is_none"
    )]
    cat_seed: Option<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    at: u64,
    giver: u32,
    uid: Option<i32>,
    mission: String,
    phase: Phase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim: Option<claims::Input>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pet_zone: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unpaid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lesson: Option<Enrollment>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phase {
    Accept,
    Report,
    Caught,
    Contact(u32),
    Vault(super::VaultTopic),
    Dave(super::DaveReply),
    Recruit,
    StopEscort,
    Study(lesson::Study),
    Private(private::Booking),
    Trade(i64),
    /// The price of equipment that a resident gave away against a debt.
    Loan(u32),
}

const BORIS: &str = "npctalk_var_mission_cleanup_promises_Boris_mission_1";
const ASKED: &str = "npctalk_var_mission_Boris_mission_1_cleanup_asked";
const DAVE: &str = "npctalk_var_mission_Dave_Permission";
const DELIVERY: &str = "npctalk_var_dialogue_intercom_completed_free_merchants_hub_delivery_1";

fn change_value(vars: &mut Values, key: &str, change: &Change) -> Result<()> {
    match change {
        Change::Set(value) => {
            vars.insert(key.into(), value.clone());
        }
        Change::Remove => {
            vars.remove(key);
        }
        Change::Adjust(by) => {
            let old = vars
                .get(key)
                .filter(|v| !v.is_empty())
                .map_or(Ok(0), |s| s.parse::<i32>())?;
            let next = old
                .checked_add(*by)
                .context("mission counter out of range")?;
            vars.insert(key.into(), next.to_string());
        }
    }
    Ok(())
}

impl MissionVariables {
    pub(super) fn satisfied(&self, variable: &str, required: u16) -> bool {
        match variable {
            "Boris_mission_1" => self
                .player
                .get(BORIS)
                .and_then(|s| s.parse::<i32>().ok())
                .is_some_and(|n| n >= i32::from(required)),
            "Dave_Permission" => self.player.get(DAVE).is_some_and(|v| v == "yes"),
            "completed_free_merchants_hub_delivery_1" => {
                self.player.get(DELIVERY).is_some_and(|v| v == "yes")
            }
            _ => false,
        }
    }
    fn contact(&mut self, def: &MissionDefinition, id: u32) -> Result<()> {
        let Goal::Assignment(task) = &def.goal else {
            bail!("not a dialogue task")
        };
        let Objective::Dialogue {
            variable, required, ..
        } = &task.action
        else {
            bail!("not a dialogue task")
        };
        ensure!(
            !self.satisfied(variable, *required),
            "mission dialogue already resolved"
        );
        match variable.as_str() {
            "Boris_mission_1" => {
                let flags = self.residents.entry(id).or_default();
                ensure!(
                    !flags.get(ASKED).is_some_and(|s| s == "yes"),
                    "already asked"
                );
                flags.insert(ASKED.into(), "yes".into());
                change_value(&mut self.player, BORIS, &Change::Adjust(1))?;
            }
            "Dave_Permission" => {
                self.player.insert(DAVE.into(), "yes".into());
            }
            "completed_free_merchants_hub_delivery_1" => {
                self.player.insert(DELIVERY.into(), "yes".into());
            }
            _ => bail!("unknown dialogue variable"),
        }
        Ok(())
    }
}

impl EventState {
    pub(super) fn first_report(&self, mission: &str) -> Option<u64> {
        self.history
            .iter()
            .find(|s| s.phase == Phase::Report && s.mission == mission)
            .map(|s| s.at)
    }

    pub(super) fn reported_at(&self, uid: i32, when: u64) -> bool {
        self.history
            .iter()
            .any(|s| s.uid == Some(uid) && s.phase == Phase::Report && s.at == when)
    }

    pub(super) fn no_earlier_report(&self, uid: i32, when: u64) -> bool {
        self.history
            .iter()
            .all(|s| s.uid != Some(uid) || s.phase != Phase::Report || when <= s.at)
    }

    pub(super) fn standing_enabled(&self) -> bool {
        self.standing.is_some()
    }

    fn apply(
        &mut self,
        step: &Step,
        def: &MissionDefinition,
        faction: &str,
        name: &str,
        standard_clearance: bool,
    ) -> Result<Option<Duty>> {
        let id = step.giver;
        let phase = step.phase;
        self.log_horde(step)?;
        if phase == Phase::Report {
            self.mission_success(id, faction, def.value)?;
        }
        let companion = self.companion_after(step.giver, faction, def, QuestStatus::Active);
        self.apply_payment(step, def, companion)?;
        self.enroll(step, def)?;
        // BN completes the report and the recruitment variables even
        // if it cannot place Steve within three squares of the survivor.
        let wants_pet = self.rewards.is_some() && def.events.rewards.pet(phase).is_some();
        let optional = wants_pet
            && self.packs.is_some()
            && step.uid.is_some()
            && step.mission == super::native::JESSE_TWO
            && phase == Phase::Report;
        ensure!(
            optional || step.pet_zone.is_some() == wants_pet,
            "invalid mission animal origin"
        );
        let script = match phase {
            Phase::Vault(topic) => {
                self.variables.vault_effect(topic)?;
                return Ok(None);
            }
            Phase::Accept => {
                ensure!(
                    self.variables.vault_offer(def, standard_clearance),
                    "missing expedition clearance"
                );
                &def.events.start
            }
            Phase::Report => &def.events.end,
            Phase::Contact(npc) => {
                self.variables.contact(def, npc)?;
                return Ok(None);
            }
            Phase::Caught => return Ok(None),
            Phase::Recruit
            | Phase::StopEscort
            | Phase::Study(_)
            | Phase::Private(_)
            | Phase::Dave(_)
            | Phase::Trade(_)
            | Phase::Loan(_) => {
                unreachable!("not a quest event")
            }
        };
        let mut relation = self.relation(id, faction);
        for effect in script {
            match effect {
                Effect::Variable { npc, key, change } => {
                    let vars = if *npc {
                        self.variables.residents.entry(id).or_default()
                    } else {
                        &mut self.variables.player
                    };
                    change_value(vars, key, change)?;
                    if *npc && vars.is_empty() {
                        self.variables.residents.remove(&id);
                    }
                }
                other => relation.apply(other),
            }
        }
        let mut duty = self.remember_relation(id, relation);
        let leave = (self.rewards.is_some() && def.events.rewards.leaves(phase))
            .then(|| self.leave_faction(name));
        if let Some(rewards) = &mut self.rewards {
            rewards.apply(step, def, &mut self.allies, &mut duty, leave)?;
        }
        if duty == Some(Duty::Guard) {
            self.stop_escort(id);
        }
        Ok(duty)
    }
}

impl World<'_> {
    /// Enable after populating the native floors. Existing assignments have
    /// already run their start hooks in BN and must retain the saved values.
    pub fn enable_mission_events(&mut self, save: Option<&BnSave>) -> Result<()> {
        self.start_mission_events(save, false)
    }

    /// The reading cursor depends on additional BN dialogue and description
    /// fields. Older saves must still validate against the earlier table.
    pub fn enable_mission_dialogue(&mut self, save: Option<&BnSave>) -> Result<()> {
        self.start_mission_events(save, true)
    }

    fn start_mission_events(&mut self, save: Option<&BnSave>, dialogue: bool) -> Result<()> {
        let c = self.community.as_mut().context("community disabled")?;
        ensure!(
            self.elapsed_moves == 0 && c.state.events.is_none(),
            "mission events require a new campaign"
        );
        let mut origin = save.and_then(BnSave::mission_origin).unwrap_or_default();
        // A loose NO_DROP file is inaccessible without its digital medium.
        if !self
            .items
            .analysis_files
            .as_ref()
            .is_some_and(|v| !v.is_empty())
        {
            origin.found_items.remove(super::ANALYSIS_FILE);
        }
        let mut hash = Fingerprint::new();
        hash.record(&origin)?;
        if dialogue {
            hash.record(&c.data.0.mission_snippets)?;
        }
        for (id, def) in c.data.missions() {
            hash.record(&(id, &def.events))?;
            if dialogue {
                hash.record(&(
                    &def.description,
                    &def.describe,
                    &def.rejected,
                    &def.success_lie,
                ))?;
            }
        }
        let mut events = EventState {
            rules: hash.finish(),
            variables: MissionVariables {
                player: origin.player.clone(),
                residents: BTreeMap::new(),
                has_og_comm_freq: false,
            },
            allies: BTreeSet::new(),
            escorts: None,
            history: Vec::new(),
            next_mission_id: origin.next_mission_id,
            rewards: None,
            payments: None,
            standing: None,
            lessons: None,
            taught_styles: None,
            spell_training: None,
            private: None,
            claims: None,
            tracker: None,
            hordes: None,
            packs: None,
            city_rules: None,
            cat_rules: None,
            contained_rules: None,
            cat_seed: None,
        };
        for n in &c.state.npcs {
            if let Some(flags) = origin.residents.get(&n.template) {
                events.variables.residents.insert(n.id, flags.clone());
            }
            if n.native_contact.as_ref().is_some_and(|r| r.follower) {
                events.allies.insert(n.id);
            }
        }
        c.state.events = Some(events);
        c.origin = Some(std::sync::Arc::new(origin));
        self.hand_over_variables();
        Ok(())
    }

    /// The variables that missions own. Without the conversations of BN these
    /// are all there are, see [`World::dialogue_variables`].
    pub fn mission_variables(&self) -> Option<&MissionVariables> {
        Some(&self.community.as_ref()?.state.events.as_ref()?.variables)
    }

    /// Completed local chains can replace the current slot immediately.
    /// Resolve a prior response from the catalog without replaying a hook.
    pub fn mission_definition(&self, id: &str) -> Option<&MissionDefinition> {
        self.community.as_ref()?.data.missions().get(id)
    }

    pub(super) fn change_company(&mut self, id: u32, phase: Phase) {
        let c = self.community.as_mut().expect("community");
        if let Some(s) = &mut c.state.events {
            if s.change_company(id, phase) {
                s.history.push(Step {
                    at: self.elapsed_moves,
                    giver: id,
                    uid: None,
                    mission: String::new(),
                    phase,
                    claim: None,
                    pet_zone: None,
                    unpaid: false,
                    lesson: None,
                });
            }
        }
    }

    pub(super) fn mission_event(&mut self, id: u32, phase: Phase) -> Result<()> {
        self.record_mission_event(id, phase, false, None, None)
    }

    pub(super) fn record_mission_event(
        &mut self,
        id: u32,
        phase: Phase,
        unpaid: bool,
        lesson: Option<Enrollment>,
        claim: Option<claims::Input>,
    ) -> Result<()> {
        let blocked_stall = phase == Phase::Report
            && self.native_packs_enabled()
            && self
                .npc(id)
                .and_then(|n| n.quest.as_ref())
                .is_some_and(|q| q.native_uid.is_some() && q.id == super::native::JESSE_TWO)
            && self.near_free(self.player, 3).is_none();
        let standard_clearance = self.in_wave(crate::world::gates::W_NECROPOLIS_CLEARANCE);
        let c = self.community.as_mut().expect("community");
        let Some(s) = &mut c.state.events else {
            return Ok(());
        };
        let n = &mut c.state.npcs[id as usize - 1];
        let q = n.quest.as_ref().context("missing mission")?;
        let def = &c.data.missions()[&q.id];
        let step = Step {
            at: self.elapsed_moves,
            giver: id,
            uid: q.native_uid,
            mission: q.id.clone(),
            phase,
            claim,
            unpaid,
            lesson,
            pet_zone: (!blocked_stall
                && s.rewards.is_some()
                && def.events.rewards.pet(phase).is_some())
            .then(|| n.zone.clone()),
        };
        let duty = s.apply(&step, def, &n.faction, &n.name, standard_clearance)?;
        let physical = s.rewards.as_ref().map(|r| r.changes(&step, def));
        s.history.push(step);
        let script = match phase {
            Phase::Accept => def.events.start.as_slice(),
            Phase::Report => &def.events.end,
            _ => &[],
        };
        let written: Vec<_> = script
            .iter()
            .filter_map(|effect| match effect {
                Effect::Variable { npc, key, .. } => Some((*npc, key.clone())),
                _ => None,
            })
            .collect();
        self.forget_said(id, &written);
        if let Some(changes) = physical {
            self.apply_mission_changes(id, changes)?;
        }
        if let Some(next) = duty {
            ensure!(
                next == Duty::Follow || !self.is_vehicle_passenger(id),
                "leave the vehicle before guarding"
            );
            self.npc_mut(id).duty = next;
        }
        Ok(())
    }

    pub(super) fn close_mission(&mut self, id: u32, def: &MissionDefinition, completed: bool) {
        let c = self.community.as_mut().expect("community");
        finish(
            &mut c.state.npcs[id as usize - 1],
            def,
            &c.data,
            c.origin.as_deref(),
            c.state.events.as_mut(),
            self.elapsed_moves,
            completed,
        );
    }
}

impl MissionDefinition {
    /// A BN follow-up can be reserved without its target map. Accept it
    /// only after the import can provide a live person to recruit.
    pub(super) fn target_available(&self, q: &Quest) -> bool {
        q.followup_of.is_none()
            || !matches!(
                self.goal,
                Goal::Person {
                    action: super::PersonGoal::Recruit,
                    ..
                }
            )
    }

    /// Resolve the supported BN add_mission form. An immediate return trip
    /// has no second payment, extra supplies, timed hooks or new NPC target.
    pub fn assigned_visit<'a>(&self, catalog: &'a CommunityCatalog) -> Option<&'a Self> {
        let next = catalog.missions().get(self.events.add_mission.as_ref()?)?;
        (self.followup.is_none()
            && matches!(self.goal, Goal::Assignment(_))
            && matches!(next.goal, Goal::Visit(_))
            && next.supplies.is_empty()
            && next.events.start.is_empty()
            && next.deadline_days.is_none())
        .then_some(next)
    }
}

pub(in crate::world) fn local_goal(goal: &Goal) -> bool {
    match goal {
        Goal::Item { .. }
        | Goal::ItemGroup { .. }
        | Goal::Days(_)
        | Goal::Skill { .. }
        | Goal::KillType(_)
        | Goal::KillSpecies(_) => true,
        Goal::All(goals) | Goal::Any(goals) => !goals.is_empty() && goals.iter().all(local_goal),
        _ => false,
    }
}

impl Origin {
    /// A saved marker can point to an unopened site. Only allow a plain
    /// retrieval if its physical object was actually loaded with this save.
    fn can_retrieve(&self, parent: Option<i32>, next: &MissionDefinition) -> bool {
        self.next_mission_id.is_some()
            && next.events.mapped_item
            && matches!(&next.goal, Goal::Item {item, count: 1} if self.found_items.contains(item))
            && (next.id != super::hospital::JOB
                || parent.is_some_and(|uid| self.medical_software.contains(&uid)))
    }
}

fn finish(
    n: &mut Npc,
    def: &MissionDefinition,
    catalog: &CommunityCatalog,
    origin: Option<&Origin>,
    events: Option<&mut EventState>,
    now: u64,
    completed: bool,
) {
    let q = n.quest.as_mut().expect("active mission");
    if completed {
        q.status = QuestStatus::Completed;
        n.completed.insert(q.id.clone());
    }
    let native = q.native_uid.is_some() || n.native_contact.is_some();
    if completed && !native && origin.is_some() {
        if let Some(next) = def
            .assigned_visit(catalog)
            .filter(|d| !n.completed.contains(&d.id))
        {
            // BN add_mission assigns the new job immediately, even though
            // ordinary followup only reserves it for a later conversation.
            let mut assigned = Quest::offered(next.id.clone());
            assigned.accepted_at = Some(now);
            assigned.status = QuestStatus::Active;
            n.quest = Some(assigned);
            return;
        }
    }
    let parent = q.native_uid;
    let saved_link = parent.and_then(|uid| origin?.followups.get(&uid));
    // A native clear_mission reserves the tracker offer even when the cabin
    // has not yet been explored. No map or matching resident is fabricated.
    let recruit = events.as_ref().is_some_and(|e| e.claims.is_some())
        && catalog.0.claims.includes(&def.native_goal);
    let tracker = events.as_ref().is_some_and(|e| e.tracker.is_some());
    let counter = events.and_then(|s| s.next_mission_id.as_mut());
    // clear_mission uses the instance's follow_up, including MISSION_NULL.
    // Without the v132 counter preserve the older template-only behavior.
    let link = if counter.is_some() {
        saved_link.or(def.followup.as_ref())
    } else {
        def.followup.as_ref()
    };
    let Some(next) = link
        .filter(|id| id.as_str() != "MISSION_NULL")
        .and_then(|id| catalog.missions().get(id))
    else {
        return;
    };
    // Only an explicit catalog self-loop with a fresh physical hand-in
    // may repeat. A saved override alone cannot turn a job into a loop.
    let repeat = counter.is_some()
        && def.id == next.id
        && def.followup.as_ref() == Some(&next.id)
        && matches!(next.goal, Goal::Item { count: 1.., .. });
    if !repeat && n.completed.contains(&next.id) {
        return;
    }
    if !native {
        n.quest = Some(Quest::offered(next.id.clone()));
        return;
    }
    let Some(origin) = origin else { return };
    // An explicit MISSION_NULL or a changed native link supersedes the
    // template. Never replace a source slot, or duplicate its journal entry.
    let special = (tracker && tracker::followup(def, next))
        || (catalog.0.native_animals
            && counter.is_some()
            && super::native::jesse_followup(&def.id, &next.id))
        || (recruit
            && matches!(
                next.goal,
                Goal::Person {
                    action: super::PersonGoal::Recruit,
                    ..
                }
            ));
    if (counter.is_none() && saved_link.is_some_and(|id| id != &next.id))
        || (!special
            && (!local_goal(&next.goal)
                || (next.events.world_target && !origin.can_retrieve(parent, next))))
        || (!repeat
            && origin
                .reserved
                .get(&n.template)
                .is_some_and(|set| set.contains(&next.id)))
        || n.quests()
            .any(|q| q.id == next.id && (!repeat || q.status != QuestStatus::Completed))
    {
        return;
    }
    let mut offer = Quest::offered(next.id.clone());
    if let Some(counter) = counter {
        let (Some(parent), Ok(uid)) = (parent, i32::try_from(*counter)) else {
            return;
        };
        offer.native_uid = Some(uid);
        offer.followup_of = Some(parent);
        *counter += 1;
    }
    n.other_quests.push(offer);
}

impl MissionEvents {
    /// The bank escort sets temporary NPCATT_FOLLOW and clears it on report.
    pub(super) fn deposit_escort(&mut self) {
        self.start.push(Effect::FollowOnly);
        self.end.push(Effect::Guard);
    }
}
