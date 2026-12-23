//! The inquiry trial changes the issuer's decision, never the kill evidence.
use super::super::{
    data::effects, talk::TalkOpinion, Community, FieldProgress, NativeReport, NativeTarget,
    NpcReport, QuestEvidence, State,
};
use super::{
    EventState, Fingerprint, Goal, MissionOpinion, Npc, Objective, Phase, Quest, QuestStatus, World,
};
use crate::{random::Random, world::STATS};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClaimResult {
    pub mission: String,
    pub at: u64,
    pub chance: u8,
    pub success: bool,
    /// Speech practice before the player's focus multiplier.
    pub practice: u8,
}

#[derive(Clone, Debug, Default, Serialize)]
pub(in crate::world::community) struct Topics {
    trial: Option<Trial>,
    clear: bool,
}

#[derive(Clone, Debug, Serialize)]
struct Trial {
    goals: BTreeSet<String>,
    difficulty: i16,
    trust: i16,
    penalty: MissionOpinion,
}

impl Topics {
    pub(in crate::world::community) fn read(&mut self, row: &Value) {
        for id in effects(&row["id"]).filter_map(Value::as_str) {
            match id {
                "TALK_MISSION_INQUIRE" => {
                    self.trial = effects(&row["responses"]).find_map(Trial::read)
                }
                "TALK_MISSION_SUCCESS_LIE" => {
                    self.clear = effects(&row["responses"]).any(|r| {
                        r["topic"] == "TALK_NONE"
                            && r["effect"] == "clear_mission"
                            && r.get("condition").is_none()
                            && r.get("opinion").is_none()
                    })
                }
                _ => {}
            }
        }
    }
    pub(super) fn includes(&self, goal: &str) -> bool {
        self.trial().is_some_and(|t| t.goals.contains(goal))
    }

    fn trial(&self) -> Option<&Trial> {
        self.trial.as_ref().filter(|_| self.clear)
    }
}

impl Trial {
    fn read(row: &Value) -> Option<Self> {
        let trial = &row["trial"];
        let failure = &row["failure"];
        if trial["type"] != "LIE"
            || row["success"] != json!({"topic":"TALK_MISSION_SUCCESS","effect":"mission_success"})
            || failure["topic"] != "TALK_MISSION_SUCCESS_LIE"
            || failure.as_object()?.len() != 2
            || row.get("effect").is_some()
        {
            return None;
        }
        let [condition, alternatives] = row["condition"]["and"].as_array()?.as_slice() else {
            return None;
        };
        if condition != "mission_incomplete"
            || row["condition"].as_object()?.len() != 1
            || alternatives.as_object()?.len() != 1
        {
            return None;
        }
        let mut goals = BTreeSet::new();
        for goal in alternatives["or"].as_array()? {
            let id = goal["mission_goal"].as_str()?;
            if goal.as_object()?.len() != 1
                || !matches!(
                    id,
                    "MGOAL_ASSASSINATE"
                        | "MGOAL_KILL_MONSTER"
                        | "MGOAL_KILL_MONSTERS"
                        | "MGOAL_KILL_MONSTER_TYPE"
                        | "MGOAL_KILL_MONSTER_SPEC"
                )
                || !goals.insert(id.to_owned())
            {
                return None;
            }
        }
        let mut trust = 3i16;
        for modifier in trial["mod"].as_array()? {
            let [key, value] = modifier.as_array()?.as_slice() else {
                return None;
            };
            if key != "TRUST" {
                return None;
            }
            trust = trust.checked_add(i16::try_from(value.as_i64()?).ok()?)?;
        }
        Some(Self {
            goals,
            difficulty: i16::try_from(trial["difficulty"].as_i64()?).ok()?,
            trust,
            penalty: serde_json::from_value(failure["opinion"].clone()).ok()?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Claims {
    rules: u64,
    records: Vec<Record>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    giver: u32,
    uid: Option<i32>,
    kills: u32,
    pub(super) result: ClaimResult,
    pub(super) hostile: bool,
}

/// Player attributes can change after the conversation. Resident stats,
/// opinion, trial rules, target and roll are reconstructed on replay.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::world::community) struct Input {
    intelligence: u8,
    perception: u8,
    pub(super) speech: u8,
    modifier: i32,
    mind_control: bool,
    kills: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    target: Option<Target>,
    /// What earlier conversations did to the resident's opinion.
    #[serde(default, skip_serializing_if = "super::super::is_zero")]
    talk: TalkOpinion,
}

/// If the next offer replaces the assignment, the living actor and its
/// response to a prior challenge still belong to the original field site.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    id: u32,
    challenged: bool,
}

impl Input {
    pub(super) fn abilities(&self) -> [u8; 2] {
        [self.intelligence, self.perception]
    }

    pub(super) fn valid_target(&self, state: &State, mission: &str, goal: &Goal) -> bool {
        let Some(t) = self.target else { return true };
        let Goal::Assignment(task) = goal else {
            return false;
        };
        let Objective::Eliminate { template } = &task.action else {
            return false;
        };
        state
            .npcs
            .get(t.id.wrapping_sub(1) as usize)
            .is_some_and(|n| {
                &n.template == template
                    && n.field_role.as_deref() == Some(mission)
                    && (!t.challenged || n.hostile)
            })
    }
}

impl Record {
    pub(super) fn matches_progress(&self, q: &Quest) -> bool {
        if self.result.success {
            q.status == QuestStatus::Completed && self.kills == q.kills
        } else {
            q.status != QuestStatus::Completed && self.kills <= q.kills
        }
    }
}

impl EventState {
    pub(super) fn past_claim(&self, id: u32, q: &Quest) -> Option<&Record> {
        self.claims
            .as_ref()?
            .records
            .iter()
            .find(|r| r.giver == id && r.uid == q.native_uid && r.result.mission == q.id)
    }

    pub(super) fn claim_record(
        &self,
        c: &Community,
        n: &Npc,
        q: &Quest,
        at: u64,
        input: Input,
    ) -> Option<Record> {
        let book = self.claims.as_ref()?;
        let trial = c.data.0.claims.trial()?;
        let def = c.data.missions().get(&q.id)?;
        if q.status != QuestStatus::Active
            || q.deadline.is_some_and(|end| end < at)
            || !trial.goals.contains(&def.native_goal)
            || input.kills < q.kills
            || input.kills > def.kills
            || !STATS.contains(&input.intelligence)
            || !STATS.contains(&input.perception)
            || self.past_claim(n.id, q).is_some()
        {
            return None;
        }
        match &def.goal {
            Goal::KillSpecies(_) | Goal::KillType(_) if input.kills < def.kills => {}
            Goal::NativeReport
                if self.has_horde(q.native_uid?)
                    || self.pack_job(q.native_uid?).is_some()
                    || matches!(
                        c.data.0.native_reports.get(&q.native_uid?),
                        Some(NativeReport::Target(
                            NativeTarget::Hunt(_)
                                | NativeTarget::HuntAny(_)
                                | NativeTarget::Eliminate(_)
                        ))
                    ) => {}
            Goal::Assignment(task)
                if matches!(
                    task.action,
                    Objective::Hunt { .. } | Objective::Eliminate { .. }
                ) => {}
            Goal::Person {
                action: super::super::PersonGoal::Eliminate,
                ..
            } => {}
            _ => return None,
        }
        let seed = c.teacher_seed?;
        let template = c.data.templates().get(&n.template)?;
        let class = c.data.classes().get(&template.class)?;
        let (intelligence, perception) = class.instructor.stats(seed, n.id);
        let speech = c
            .teacher_levels(n)?
            .find(|(key, _, _)| *key == "speech")
            .map_or(0, |row| row.2);
        let base = n.native_contact.as_ref();
        let standing = self.standing.as_ref()?.opinions.get(&n.id);
        let paid = self.payments.as_ref().and_then(|p| p.opinions.get(&n.id));
        let trust = i64::from(base.map_or(0, |o| o.trust))
            + i64::from(standing.map_or(0, |o| o.trust))
            + i64::from(paid.map_or(0, |o| o.trust))
            + i64::from(input.talk.trust);
        // NPCs without a saved personality use the neutral aggression baseline.
        let aggression = match &class.instructor {
            super::tuition::Instructor::Saved(record) => record.aggression,
            _ => 0,
        };
        let angry = |anger: i32, fear: i32| i64::from(anger) - i64::from(fear);
        let hostility = i64::from(aggression)
            + base.map_or(0, |o| angry(o.anger, o.fear))
            + standing.map_or(0, |o| angry(o.anger, o.fear))
            + paid.map_or(0, |o| angry(o.anger, o.fear))
            + angry(input.talk.anger, input.talk.fear)
            + angry(trial.penalty.anger, trial.penalty.fear);
        let talk = |i: u8, p: u8, s: u8| i64::from(i) + i64::from(p) + 3 * i64::from(s);
        let score = i64::from(trial.difficulty)
            + talk(input.intelligence, input.perception, input.speech)
            - talk(intelligence, perception, speech)
            + trust * i64::from(trial.trust)
            + i64::from(input.modifier);
        let chance = if input.mind_control {
            100
        } else {
            score.clamp(0, 100) as u8
        };
        let key = (u64::from(n.id) << 32) | u64::try_from(book.records.len()).ok()?;
        let success = Random(seed ^ 0x636c_6169_6d5f_6e70 ^ key).below(100) < u64::from(chance);
        Some(Record {
            giver: n.id,
            uid: q.native_uid,
            kills: input.kills,
            hostile: !success && hostility >= 20,
            result: ClaimResult {
                at,
                mission: q.id.clone(),
                chance,
                success,
                practice: (100 - chance) / if success { 10 } else { 7 },
            },
        })
    }

    pub(super) fn store_claim(&mut self, topics: &Topics, record: Record) -> Result<()> {
        if !record.result.success {
            let penalty = topics.trial().context("missing lie trial")?.penalty;
            self.standing
                .as_mut()
                .context("missing mission standing")?
                .opinions
                .entry(record.giver)
                .or_default();
            self.scripted_reply(record.giver, penalty)?;
        }
        self.claims
            .as_mut()
            .context("claims disabled")?
            .records
            .push(record);
        Ok(())
    }
}

impl State {
    /// Whether an opinion of a conversation decided about a false report.
    pub(in crate::world::community) fn claims_after_talk(&self) -> bool {
        let history = self.events.iter().flat_map(|e| &e.history);
        history
            .filter_map(|step| step.claim)
            .any(|input| input.talk != TalkOpinion::default())
    }
    pub(in crate::world::community) fn claimed_target(
        &self,
        id: u32,
        mission: &str,
    ) -> Option<bool> {
        self.events.as_ref()?.history.iter().find_map(|step| {
            let t = step.claim?.target?;
            (t.id == id && step.mission == mission).then_some(t.challenged)
        })
    }
    pub(in crate::world::community) fn claimed_success(&self, mission: &str) -> bool {
        self.events
            .as_ref()
            .and_then(|e| e.claims.as_ref())
            .is_some_and(|b| {
                b.records
                    .iter()
                    .any(|r| r.result.mission == mission && r.result.success)
            })
    }
    pub(in crate::world::community) fn claim_hostility(&self, id: u32) -> bool {
        self.events
            .as_ref()
            .and_then(|s| s.claims.as_ref())
            .is_some_and(|book| book.records.iter().any(|r| r.giver == id && r.hostile))
    }
    pub(in crate::world::community) fn exposed_job(&self, id: u32, mission: &str) -> bool {
        self.events
            .as_ref()
            .and_then(|s| s.claims.as_ref())
            .is_some_and(|book| {
                book.records.iter().any(|r| {
                    r.giver == id
                        && !r.result.success
                        && !r.hostile
                        && r.result.mission == mission
                        && r.uid.is_none()
                })
            })
    }
    pub(in crate::world::community) fn claimed(&self, id: u32, q: &Quest, success: bool) -> bool {
        self.events
            .as_ref()
            .and_then(|e| e.past_claim(id, q))
            .is_some_and(|r| !r.hostile && r.result.success == success && r.matches_progress(q))
    }
}

impl World<'_> {
    pub fn enable_mission_claims(&mut self) -> Result<()> {
        let mut hash = Fingerprint::new();
        hash.record(&self.map().catalog().mission_lie_modifiers())?;
        let c = self.community.as_mut().context("missing community")?;
        hash.record(&c.data.0.claims)?;
        hash.record(&c.teacher_seed.context("missing resident skill seed")?)?;
        for (id, def) in c.data.missions() {
            hash.record(&(id, &def.native_goal, &def.success_lie))?;
        }
        for (id, class) in c.data.classes() {
            hash.record(&(id, &class.instructor))?;
        }
        let e = c.state.events.as_mut().context("missing mission events")?;
        ensure!(
            self.elapsed_moves == 0
                && e.history.is_empty()
                && e.claims.is_none()
                && e.standing.is_some(),
            "mission claims require a new campaign with standing"
        );
        e.claims = Some(Claims {
            rules: hash.finish(),
            records: vec![],
        });
        Ok(())
    }

    fn claim_offer(&self, id: u32, index: usize) -> Option<(Input, Record)> {
        self.can_talk(id).ok()?;
        let c = self.community.as_ref()?;
        let n = self.npc(id)?;
        let q = n.quests().nth(index)?;
        let input = Input {
            intelligence: self
                .effective_intelligence(self.training().map_or(8, |t| t.stats.intelligence)),
            perception: self.perception(),
            speech: self.skill("speech"),
            modifier: self.mission_lie_modifier(),
            mind_control: self.has_mutation("DEBUG_MIND_CONTROL")
                || self
                    .training()
                    .is_some_and(|t| t.has_trait("DEBUG_MIND_CONTROL")),
            kills: q.kills,
            target: match &q.evidence {
                Some(QuestEvidence::Field {
                    progress: FieldProgress::Eliminate { npc, challenged },
                    ..
                }) => Some(Target {
                    id: *npc,
                    challenged: *challenged,
                }),
                _ => None,
            },
            talk: n.talk_opinion(),
        };
        let record = c
            .state
            .events
            .as_ref()?
            .claim_record(c, n, q, self.elapsed_moves, input)?;
        let done = match (&c.data.missions()[&q.id].goal, &q.evidence) {
            (Goal::NativeReport, _) => {
                self.native_ready(q.native_uid?, self.target(q.native_uid?)?)
            }
            (Goal::Assignment(task), Some(QuestEvidence::Field { zone, progress })) => {
                self.field_ready(task, zone, progress)
            }
            (Goal::Person { .. }, Some(QuestEvidence::Person { npc, .. })) => {
                !self.npc(*npc)?.alive()
            }
            _ => false,
        };
        (!done).then_some((input, record))
    }

    pub fn mission_claim_chance(&self, id: u32, index: usize) -> Option<u8> {
        Some(self.claim_offer(id, index)?.1.result.chance)
    }

    pub fn mission_claim_penalty(&self) -> Option<MissionOpinion> {
        let c = self.community.as_ref()?;
        c.state.events.as_ref()?.claims.as_ref()?;
        Some(c.data.0.claims.trial()?.penalty)
    }

    pub fn mission_claim_exposed(&self, id: u32, index: usize) -> bool {
        self.community.as_ref().is_some_and(|c| {
            self.npc(id)
                .and_then(|n| n.quests().nth(index))
                .is_some_and(|q| c.state.claimed(id, q, false))
        })
    }

    pub fn last_mission_claim(&self, id: u32) -> Option<&ClaimResult> {
        let claims = self
            .community
            .as_ref()?
            .state
            .events
            .as_ref()?
            .claims
            .as_ref()?;
        Some(&claims.records.iter().rev().find(|r| r.giver == id)?.result)
    }

    pub(in crate::world::community) fn resolve_mission_claim(
        &mut self,
        id: u32,
        report: &mut NpcReport,
    ) -> Result<Option<Input>> {
        let (input, record) = self
            .claim_offer(id, 0)
            .context("no incomplete kill mission")?;
        let result = record.result.clone();
        let hostile = record.hostile;
        let c = self.community.as_mut().expect("community");
        c.state
            .events
            .as_mut()
            .expect("mission events")
            .store_claim(&c.data.0.claims, record)?;
        if result.practice > 0 {
            self.practice("speech", u32::from(result.practice), 10);
        }
        let success = result.success;
        if !success {
            self.record_mission_event(id, Phase::Caught, false, None, Some(input))?;
            if hostile {
                self.npc_mut(id).hostile = true;
            } else {
                let def = self.npc_quest(id).expect("quest").clone();
                report.message.clone_from(&def.success_lie);
                self.close_mission(id, &def, false);
            }
        }
        report.claim = Some(result);
        Ok(success.then_some(input))
    }
}
