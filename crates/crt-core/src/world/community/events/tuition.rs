//! The regular TALK_TRAIN routes have different entry conditions. The
//! price uses is_player_ally, which excludes a temporary walking companion.
use super::super::{
    data::effects, supply::DialogueModifiers, teachers::Distribution, InstructorRecord,
};
use super::{Duty, Fingerprint, Npc, World};
use crate::random::Random;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(in crate::world::community) const UYEN_TEACH: &str = "npctalk_var_knowledge_flag_Uyen_teach";
pub(in crate::world::community) const FOOD_TRAIN_SUCCESS: &str =
    "npctalk_var_dialogue_foodperson_npc_success_training";
pub(in crate::world::community) const FOOD_TRAIN_FAILURE: &str =
    "npctalk_var_dialogue_foodperson_npc_failed_training";
pub(super) const IMPRESSED: &str = "npctalk_var_dialogue_foodperson_npc_foodperson_impressed";
pub(super) const SHARING: &str = "npctalk_var_dialogue_foodperson_npc_foodpersons_sharing";

#[derive(Clone, Debug, Serialize)]
pub(in crate::world::community) enum Instructor {
    Class {
        intelligence: Option<Distribution>,
        perception: Option<Distribution>,
    },
    Saved(InstructorRecord),
}

impl Instructor {
    pub(in crate::world::community) fn class(row: &Value) -> Self {
        Self::Class {
            intelligence: Distribution::read(&row["bonus_int"]),
            perception: Distribution::read(&row["bonus_per"]),
        }
    }

    pub(in crate::world::community) fn stats(&self, seed: u64, id: u32) -> (u8, u8) {
        match self {
            // Do not replace a missing field in a native save with class
            // rolls. Use the character baseline only for the estimate.
            Self::Saved(r) => (r.intelligence.unwrap_or(8), r.perception.unwrap_or(8)),
            Self::Class {
                intelligence,
                perception,
            } => {
                let mut rolls = Random(seed ^ 0x7475_746f_725f_6971 ^ u64::from(id));
                let mut stat = |bonus: &Option<Distribution>| {
                    let base = (0..4).map(|_| 1 + rolls.below(3) as i32).sum::<i32>();
                    let extra = bonus.as_ref().and_then(|v| v.roll(&mut rolls)).unwrap_or(0);
                    base.saturating_add(extra).clamp(0, 255) as u8
                };
                (stat(intelligence), stat(perception))
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingRoute {
    Ally,
    Uyen,
    Foodperson,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrainingBlock {
    Driving,
    Thirst,
    Hunger,
    Fatigue,
    Cooldown,
    Refused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TrainingOffer {
    pub route: TrainingRoute,
    pub free: bool,
    pub chance: Option<u8>,
    pub blocked: Option<TrainingBlock>,
}

impl TrainingRoute {
    /// BN charges in cents. A martial art has no numeric student level.
    pub fn price(free: bool, student: Option<u8>) -> u32 {
        if free {
            0
        } else {
            student.map_or(800, |n| 1000 * (1 + u32::from(n)).pow(2))
        }
    }

    /// A dialogue attempt uses its own stream, independent of combat,
    /// trader inventory and how often the player inspected the menu.
    pub fn roll(seed: u64, id: u32, attempt: u32, chance: u8) -> bool {
        let key = u64::from(id) << 32 | u64::from(attempt);
        Random(seed ^ 0x7472_6169_6e5f_6e70 ^ key).below(100) < u64::from(chance)
    }
}

impl TrainingOffer {
    pub fn price(&self, student: Option<u8>) -> u32 {
        TrainingRoute::price(self.free, student)
    }

    pub fn resolve(&self, seed: u64, id: u32, attempt: u32) -> bool {
        self.blocked.is_none()
            && self
                .chance
                .map_or(true, |p| TrainingRoute::roll(seed, id, attempt, p))
    }

    /// Direct topic transitions never roll persuasion or train speech.
    pub fn practice(&self, success: bool) -> u32 {
        self.chance
            .filter(|_| self.blocked.is_none())
            .map_or(0, |p| {
                100u32.saturating_sub(u32::from(p)) / if success { 10 } else { 7 }
            })
    }
}

/// Only recognize the BN training dialogue. Extra trial types or further
/// effects need separate handling and must not turn into a free lesson.
#[derive(Clone, Copy, Debug, Serialize)]
struct Trial {
    difficulty: i16,
    trust: i16,
    value: i16,
    anger: i16,
}

impl Trial {
    fn read(row: &Value) -> Option<Self> {
        if row["type"] != "PERSUADE" {
            return None;
        }
        // talk_trial::calc_chance adds trust * 2 and value before the
        // topic's modifiers. Compute in i64 even for imported opinions.
        let mut trial = Self {
            difficulty: i16::try_from(row["difficulty"].as_i64()?).ok()?,
            trust: 2,
            value: 1,
            anger: 0,
        };
        for pair in row["mod"].as_array()? {
            let dest = match pair[0].as_str()? {
                "TRUST" => &mut trial.trust,
                "VALUE" => &mut trial.value,
                "ANGER" => &mut trial.anger,
                _ => return None,
            };
            *dest = dest.checked_add(i16::try_from(pair[1].as_i64()?).ok()?)?;
        }
        Some(trial)
    }

    fn chance(self, w: &World, npc: &Npc, teacher: i32) -> u8 {
        if w.has_mutation("DEBUG_MIND_CONTROL")
            || w.training()
                .is_some_and(|t| t.has_trait("DEBUG_MIND_CONTROL"))
        {
            return 100;
        }
        let intelligence =
            w.effective_intelligence(w.training().map_or(8, |t| t.stats.intelligence));
        let talk =
            i32::from(intelligence) + i32::from(w.perception()) + 3 * i32::from(w.skill("speech"));
        let modifiers = w
            .mutations()
            .map(|m| i64::from(m.social[0]))
            .chain(
                w.installed_bionics()
                    .filter(|(b, _)| b.passive_dialogue())
                    .map(|(b, _)| i64::from(b.social[0])),
            )
            .sum::<i64>();
        let mut score = i64::from(self.difficulty) + i64::from(talk - teacher / 2) + modifiers;
        let mut add = |trust: i32, value: i32, anger: i32| {
            score += i64::from(self.trust) * i64::from(trust)
                + i64::from(self.value) * i64::from(value)
                + i64::from(self.anger) * i64::from(anger);
        };
        if let Some(o) = &npc.native_contact {
            add(o.trust, o.value, o.anger);
        }
        if let Some(o) = w.mission_opinions().and_then(|v| v.get(&npc.id)) {
            add(o.trust, o.value, o.anger);
        }
        if let Some(o) = w.volunteer_opinions().and_then(|v| v.get(&npc.id)) {
            add(o.trust, o.value, o.anger);
        }
        let o = npc.talk_opinion();
        add(o.trust, o.value, o.anger);
        score.clamp(0, 100) as u8
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub(in crate::world::community) struct Topics {
    ally_request: bool,
    ally: Option<Trial>,
    uyen: bool,
    food: Option<Trial>,
    food_direct: bool,
}

impl Topics {
    pub(in crate::world::community) fn read(&mut self, row: &Value) {
        for id in effects(&row["id"]).filter_map(Value::as_str) {
            let replies = || effects(&row["responses"]);
            match id {
                "TALK_FRIEND" => {
                    self.ally_request = replies().any(|r| r["success"]["topic"] == "TALK_TRAIN_PERSUADE"
                        && r["failure"]["topic"] == "TALK_DENY_TRAIN"
                        && r["condition"] == json!({"not":"is_by_radio"})
                        && r["trial"] == json!({"type":"CONDITION","condition":{"not":{"or":[
                            {"npc_need":"thirst","amount":80},{"npc_need":"hunger","amount":160},
                            {"npc_need":"fatigue","level":"TIRED"},{"npc_has_effect":"asked_to_train"},
                            "u_driving","npc_driving"
                        ]}}}));
                }
                "TALK_TRAIN_PERSUADE" => {
                    self.ally = replies()
                        .find(|r| {
                            r["success"]["topic"] == "TALK_TRAIN"
                                && r["failure"]["effect"]
                                    == json!({"npc_add_effect":"asked_to_train","duration":3600})
                        })
                        .and_then(|r| Trial::read(&r["trial"]));
                }
                "TALK_REFUGEE_Uyen_Teach" => {
                    self.uyen = row["speaker_effect"]["effect"]
                        == json!({
                            "u_add_var":"Uyen_teach","type":"knowledge","context":"flag","value":"yes"
                        })
                        && replies()
                            .any(|r| r["topic"] == "TALK_TRAIN" && r.get("effect").is_none());
                }
                // TALK_TRUE_FOODPERSON is the greeting. Its normal chat
                // response opens MAIN, which owns both teaching options.
                "TALK_FOODPERSON_MAIN" => {
                    self.food = replies()
                        .find(|r| {
                            r["success"]["topic"] == "TALK_FOODPERSON_TRAINING"
                                && r["failure"]["topic"] == "TALK_FOODPERSON_NOTRAINING"
                        })
                        .and_then(|r| Trial::read(&r["trial"]));
                    self.food_direct =
                        replies().any(|r| r["topic"] == "TALK_TRAIN" && r.get("effect").is_none());
                }
                _ => {}
            }
        }
    }
}

pub(super) fn uyen_topic(chat: &str) -> bool {
    matches!(
        chat,
        "TALK_REFUGEE_Uyen_1"
            | "TALK_REFUGEE_Uyen_1_firstmeet"
            | "TALK_REFUGEE_Uyen_2"
            | "TALK_REFUGEE_Uyen_Background"
            | "TALK_REFUGEE_Uyen_Situation"
            | "TALK_REFUGEE_Uyen_Teach"
    )
}

impl World<'_> {
    /// The ally conversation checks the stored calorie deficit, without
    /// subtracting food that is still in the stomach. All bounds are strict.
    fn training_block(&self, npc: &Npc, until: u64) -> Option<TrainingBlock> {
        let needs = &npc.needs;
        if !self.passenger_only() && self.boarded_vehicle().is_some_and(|v| v.speed != 0) {
            Some(TrainingBlock::Driving)
        } else if needs.thirst > 80 {
            Some(TrainingBlock::Thirst)
        } else if (needs.healthy_kcal - needs.stored_kcal) / 10 > 160 {
            Some(TrainingBlock::Hunger)
        } else if needs.fatigue > 191 {
            Some(TrainingBlock::Fatigue)
        } else if self.elapsed_moves() < until {
            Some(TrainingBlock::Cooldown)
        } else {
            None
        }
    }

    /// Ask about a private lesson independently of the current mission.
    /// A named tutor may admit a student without the ally persuasion trial.
    pub fn training_offer(&self, id: u32, blocked_until: u64) -> Option<TrainingOffer> {
        self.can_talk(id).ok()?;
        let c = self.community.as_ref()?;
        let seed = c.teacher_seed?;
        let n = self.npc(id)?;
        let template = c.data.templates().get(&n.template)?;
        let events = c.state.events.as_ref()?;
        let topics = &c.data.0.tuition;
        let free = events.allies.contains(&id) || n.faction == "your_followers";
        let chat = template.chat.as_str();
        let blocked_until = blocked_until.max(n.refuses_lessons_until());
        let (route, trial, blocked) =
            if free && (n.duty == Duty::Follow || chat == "TALK_FRIEND") && topics.ally_request {
                (
                    TrainingRoute::Ally,
                    Some(topics.ally?),
                    self.training_block(n, blocked_until),
                )
            } else if topics.uyen && uyen_topic(chat) {
                (TrainingRoute::Uyen, None, None)
            } else if matches!(chat, "TALK_TRUE_FOODPERSON" | "TALK_FOODPERSON_MAIN") {
                let yes = |name: &str| {
                    events
                        .variables
                        .residents
                        .get(&id)
                        .and_then(|v| v.get(name))
                        .is_some_and(|v| v == "yes")
                };
                let failed = yes(FOOD_TRAIN_FAILURE);
                let direct = yes(FOOD_TRAIN_SUCCESS)
                    || yes(IMPRESSED)
                    || (yes(SHARING) && self.foodperson_costume());
                let trial = if failed || (direct && topics.food_direct) {
                    None
                } else if direct {
                    return None;
                } else {
                    Some(topics.food?)
                };
                (
                    TrainingRoute::Foodperson,
                    trial,
                    failed.then_some(TrainingBlock::Refused),
                )
            } else {
                return None;
            };
        let chance = if let Some(t) = trial {
            let class = c.data.classes().get(&template.class)?;
            let (intelligence, perception) = class.instructor.stats(seed, id);
            let speech = c
                .teacher_levels(n)?
                .find(|(key, _, _)| *key == "speech")
                .map_or(0, |row| row.2);
            let talk = i32::from(intelligence) + i32::from(perception) + 3 * i32::from(speech);
            Some(t.chance(self, n, talk))
        } else {
            None
        };
        Some(TrainingOffer {
            route,
            free,
            chance,
            blocked,
        })
    }

    fn foodperson_costume(&self) -> bool {
        self.has_mutation("PROF_FOODP")
            || self.training().is_some_and(|t| t.has_trait("PROF_FOODP"))
            || self
                .worn_armor_ids()
                .filter_map(|id| self.instance(id))
                .any(|i| {
                    matches!(
                        self.item_id(i.kind),
                        "foodperson_mask" | "foodperson_mask_on"
                    )
                })
    }

    /// The native duration is already the remaining time, relative to the
    /// start of this CRT world. No absolute calendar offset is needed.
    pub fn initial_training_cooldowns(&self) -> BTreeMap<u32, u64> {
        self.npcs()
            .filter_map(|n| {
                let data = &self.community.as_ref()?.data;
                let class = &data.templates().get(&n.template)?.class;
                let Instructor::Saved(record) = &data.classes().get(class)?.instructor else {
                    return None;
                };
                (record.asked_until > 0).then_some((n.id, record.asked_until))
            })
            .collect()
    }

    /// Only the private training revision includes class attributes and
    /// regular dialogue trials in its extra rule fingerprint.
    pub fn training_rules_hash(&self) -> Result<u64> {
        let c = self.community.as_ref().context("missing community")?;
        let mut hash = Fingerprint::new();
        hash.record(&c.data.0.tuition)?;
        hash.record(&DialogueModifiers::read(self.map().catalog()))?;
        for (id, class) in c.data.classes() {
            hash.record(&(id, &class.instructor))?;
        }
        hash.record(&[
            UYEN_TEACH,
            FOOD_TRAIN_SUCCESS,
            FOOD_TRAIN_FAILURE,
            IMPRESSED,
            SHARING,
        ])?;
        Ok(hash.finish())
    }
}
