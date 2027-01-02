//! Conversations by the talk topics of BN: which topic a resident opens with,
//! the line they say, the replies on offer and what a chosen reply does.
//!
//! `topics` reads the data, `conditions` tests it against the world and
//! `effects` changes the world. This module keeps what a conversation leaves
//! behind. A game of an earlier wave shows only the first line of a topic.
use super::{
    events::tuition::{Instructor, TrainingRoute},
    features::{Case, Feature},
    CommunityCatalog, Duty, Goal, MissionTopic, Npc, NpcAction, NpcReport, Quest, QuestStatus,
    ResidentRewards, World,
};
use crate::random::Random;
use crate::world::{gates, SaveFault};
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    cell::{OnceCell, RefCell},
    collections::{BTreeMap, BTreeSet},
    fmt,
    rc::Rc,
};

mod conditions;
mod distant;
mod effects;
mod given;
mod papers;
mod progress;
pub use progress::dialogue_mission_gaps;
mod risk;
pub(super) mod speech;
use speech::{Phrase, Word};
pub use speech::{Piece, Speech};
mod topics;
mod variables;
use conditions::{Condition, Who};
use effects::Effect;
pub(super) use topics::{times_effect, Topics};
use topics::{Factor, Line, Outcome, Reply, Switch, TrialKind, Wording, BACK, DONE};
use variables::Values;

/// The first wave with these conversations.
pub(super) const WAVE: u16 = 2;
/// Going round in circles forgets the oldest topics.
const DEEPEST: usize = 64;
/// BN has this effect for every way to ask for lessons. CRT's own request
/// keeps its end in the account of the teacher.
const REFUSED_LESSON: &str = "asked_to_train";

type Effects = BTreeMap<String, Option<u64>>;

/// What talking left behind in one resident.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Talk {
    /// The player has already spoken with this resident.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    met: bool,
    /// The topics of the open conversation. The last one is on screen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    open: Vec<Open>,
    /// An exchange started out of reach stays speech-only until it ends.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    distant: bool,
    /// The next conversation starts here instead of at the template's topic.
    #[serde(skip_serializing_if = "Option::is_none")]
    first: Option<String>,
    /// The mission that the open conversation is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    quest: Option<usize>,
    #[serde(skip_serializing_if = "super::is_zero")]
    opinion: TalkOpinion,
    /// The line and the replies on screen follow from this.
    #[serde(skip_serializing_if = "super::is_zero")]
    before: Before,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    vars: Values,
    /// When each effect ends. One without an end stays.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    effects: Effects,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    traits: BTreeSet<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    hostile: bool,
    /// Missions that a reply gave.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    given: BTreeSet<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Open {
    topic: String,
    /// Chooses among the variants of a line, so a resumed game repeats it.
    roll: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    item: Option<String>,
}

/// What the resident changed right after the line on screen, as it was when
/// they said it. Somebody whom the player meets first notes the meeting then,
/// but the line and the replies are still those for a stranger.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Before {
    #[serde(skip_serializing_if = "super::is_zero")]
    player: Past,
    #[serde(skip_serializing_if = "super::is_zero")]
    resident: Past,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Past {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    vars: BTreeMap<String, Option<String>>,
    /// Whether each effect was there.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    effects: BTreeMap<String, bool>,
}

/// What a resident thinks of the player because of these conversations.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct TalkOpinion {
    pub trust: i32,
    pub fear: i32,
    pub value: i32,
    pub anger: i32,
}

/// What a resident thinks of the player for all reasons together. Four sums
/// of saved numbers always fit, and so does what is computed from them.
#[derive(Clone, Copy, Debug, Default)]
struct Regard {
    trust: i64,
    fear: i64,
    value: i64,
    anger: i64,
}

/// What an observer can make out about a resident during a conversation.
/// Ranges are the lower and upper bounds shown in BN, in Str/Dex/Int/Per order.
#[derive(Debug, PartialEq, Eq)]
pub struct SizeUp {
    pub stats: [Option<std::ops::Range<i32>>; 4],
    pub fatigue: Option<i32>,
    /// Estimated seconds before needing sleep or water. Zero means thirsty now.
    pub sleep_in: Option<i64>,
    pub water_in: Option<i64>,
    pub hungry: bool,
}

/// What the player takes from one conversation to the next.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Memory {
    /// Starts with the first roll.
    #[serde(skip_serializing_if = "Option::is_none")]
    rng: Option<Random>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    vars: Values,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    effects: Effects,
}

/// The open topic of a conversation as the player sees it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TalkView {
    pub topic: String,
    pub line: String,
    /// The line for a screen in another language.
    #[serde(skip)]
    pub speech: Speech,
    pub replies: Vec<TalkReply>,
    /// Names this visit of the topic. A step to a topic draws a new one.
    #[serde(skip)]
    pub visit: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct TalkReply {
    pub text: String,
    /// The text for a screen in another language.
    #[serde(skip)]
    pub speech: Speech,
    /// The kind of a trial and its chance in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trial: Option<(TalkTrial, u8)>,
    /// Why this cannot be chosen now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<TalkLock>,
    /// BN asks "You may be attacked!" before it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hostile: bool,
    /// BN asks "You'll be helpless!" before it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub helpless: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkTrial {
    Lie,
    Persuade,
    Intimidate,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkLock {
    /// The BN name of a condition, effect or topic that CRT does not have.
    Unsupported(String),
    /// A mission or another dialogue decides this variable, effect or paper.
    Mission(String),
    /// Cents of trade credit that are missing.
    Credit(u32),
    Items {
        item: String,
        count: u32,
    },
    Distrust,
    NothingToGive,
    MissionUnavailable,
    WorkUnavailable,
    OutOfReach,
}

impl fmt::Display for TalkLock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(name) => write!(f, "not supported yet: {name}"),
            Self::Mission(name) => write!(f, "decided by a mission: {name}"),
            Self::Credit(cents) => {
                write!(f, "needs ${}.{:02} more credit", cents / 100, cents % 100)
            }
            Self::Items { item, count } => write!(f, "needs {count} {item}"),
            Self::Distrust => write!(f, "their faction distrusts you"),
            Self::NothingToGive => write!(f, "they have nothing to give"),
            Self::MissionUnavailable => write!(f, "this mission is not available"),
            Self::WorkUnavailable => write!(f, "they cannot do that work right now"),
            Self::OutOfReach => write!(f, "move closer to do that"),
        }
    }
}

impl Past {
    fn between(old: &(Values, Effects), new: &(Values, Effects)) -> Self {
        let keys: BTreeSet<_> = old.0.keys().chain(new.0.keys()).collect();
        let vars = keys
            .into_iter()
            .filter(|&key| old.0.get(key) != new.0.get(key));
        let ids: BTreeSet<_> = old.1.keys().chain(new.1.keys()).collect();
        let had = |id| old.1.contains_key(id);
        let effects = ids
            .into_iter()
            .filter(|&id| had(id) != new.1.contains_key(id));
        Self {
            vars: vars
                .map(|key| (key.clone(), old.0.get(key).cloned()))
                .collect(),
            effects: effects.map(|id| (id.clone(), had(id))).collect(),
        }
    }
}

impl TalkOpinion {
    fn add(&mut self, by: topics::Opinion) {
        self.trust = self.trust.saturating_add(by.trust);
        self.fear = self.fear.saturating_add(by.fear);
        self.value = self.value.saturating_add(by.value);
        self.anger = self.anger.saturating_add(by.anger);
    }
}

/// How a step of a conversation went.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize)]
pub struct TalkStep {
    /// The result of a trial.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<bool>,
    /// Another screen that the resident agreed to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub menu: Option<TalkMenu>,
    /// What a resident still says who was told to attack. The talk has ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parting: Option<String>,
    #[serde(skip)]
    pub parting_speech: Speech,
    pub ended: bool,
    /// The resident chatted for a while, which lifts the mood.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub chatted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkMenu {
    Trade,
    Train,
}

pub(super) const TALK: Feature = Feature {
    name: "talk",
    wave: WAVE,
    check: Some(|case| {
        ensure!(case.sound_memory(), SaveFault::TalkMemory);
        ensure!(case.sound_variables(), SaveFault::TalkVariables);
        let talk = case.npc.features.talk.as_ref();
        ensure!(
            talk.map_or(true, |talk| case.sound(talk)),
            SaveFault::Conversation(case.npc.name.clone())
        );
        ensure!(
            case.world.in_wave(WAVE) || case.saved.lent(case.npc.id) == 0,
            "a loan needs the rules of wave {WAVE}"
        );
        ensure!(
            case.world.in_wave(WAVE) || !case.saved.claims_after_talk(),
            "an opinion of a talk needs the rules of wave {WAVE}"
        );
        Ok(())
    }),
    hostile: |npc| npc.features.talk.as_ref()?.hostile.then_some(true),
    pass: |w, id, _| w.pass_talk(id),
    ..Feature::NONE
};

impl Case<'_, '_> {
    fn sound(&self, talk: &Talk) -> bool {
        let (w, npc) = (self.world, self.npc);
        let topics = &self.data().0.topics;
        let known = |id: &str| id == DONE || known(topics, id);
        *talk != Talk::default()
            && talk.open.len() <= DEEPEST
            && talk.open.iter().all(|open| {
                let item = open.item.as_deref();
                known(&open.topic)
                    && item.map_or(true, |id| w.map.catalog().item_kind(id).is_some())
            })
            && talk.first.as_deref().map_or(true, known)
            && talk.quest.map_or(true, |i| i < npc.quests().count())
            && (talk.open.is_empty() || talk.met && npc.alive() && !npc.hostile)
            && (!talk.distant || !talk.open.is_empty() && talk.before == Before::default())
            && sound_effects(&talk.effects, Who::Resident, topics, w.elapsed_moves)
            && talk.traits.iter().all(|id| topics.teaches(id))
            && self.sound_past(talk)
    }

    /// Only the topic on screen can have changed something just now.
    fn sound_past(&self, talk: &Talk) -> bool {
        let topic = talk.open.last();
        let topic = topic.and_then(|open| self.data().0.topics.get(&open.topic));
        let sides = [
            (Who::Player, &talk.before.player),
            (Who::Resident, &talk.before.resident),
        ];
        sides.into_iter().all(|(who, past)| {
            let opens = |test: &dyn Fn(&topics::Opener) -> bool| {
                topic.is_some_and(|topic| topic.openers.iter().any(test))
            };
            let topics = &self.data().0.topics;
            let changes = |o: &topics::Opener, key: &str| {
                o.writes(who, key) || topics.keeps(key) && self.world.steps(&o.act) > 0
            };
            past.vars.keys().all(|key| opens(&|o| changes(o, key)))
                && past.effects.keys().all(|id| opens(&|o| o.affects(who, id)))
        })
    }

    fn sound_memory(&self) -> bool {
        let topics = &self.data().0.topics;
        self.saved.talk.as_ref().map_or(true, |memory| {
            let timed = |id: &String| self.world.is_timed(Who::Player, id);
            self.world.in_wave(WAVE)
                && !memory.effects.keys().any(timed)
                && sound_effects(
                    &memory.effects,
                    Who::Player,
                    topics,
                    self.world.elapsed_moves,
                )
        })
    }

    fn data(&self) -> &CommunityCatalog {
        &self.world.community.as_ref().expect("enabled").data
    }
}

impl World<'_> {
    fn resident_rolls(&self, id: u32, stream: u64) -> Random {
        let seed = self.community.as_ref().and_then(|c| c.teacher_seed);
        Random(seed.unwrap_or(0) ^ stream ^ u64::from(id))
    }

    /// The traits that the class of a resident gives, the same at every visit
    /// and without a place in the save. Nothing is made up for somebody who
    /// has a past in BN.
    pub fn resident_traits(&self, npc: &Npc) -> BTreeSet<String> {
        match npc.native_contact {
            None => self.class_traits(npc),
            Some(_) => BTreeSet::new(),
        }
    }

    pub(super) fn class_traits(&self, npc: &Npc) -> BTreeSet<String> {
        let traits = self.community.as_ref().and_then(|c| {
            let class = &c.data.templates().get(&npc.template)?.class;
            let mut rolls = self.resident_rolls(npc.id, 0x7461_6c6b_7472_6169);
            Some(c.data.0.topics.people.traits(class, &mut rolls))
        });
        traits.unwrap_or_default()
    }

    /// Whether others say "he" of this resident.
    pub fn resident_is_man(&self, npc: &Npc) -> bool {
        let mut rolls = self.resident_rolls(npc.id, 0x7461_6c6b_5f6d_616e);
        self.community
            .as_ref()
            .is_some_and(|c| c.data.0.topics.people.man(&npc.template, &mut rolls))
    }
}

/// Only a topic can have left these behind.
fn sound_effects(effects: &Effects, who: Who, topics: &Topics, now: u64) -> bool {
    effects
        .iter()
        .all(|(id, until)| topics.affects(who, id) && until.map_or(true, |until| until > now))
}

/// Topics that BN answers in code. Some have replies in the data as well.
fn built_in(topic: &str) -> Option<&'static str> {
    Some(match topic {
        "TALK_DEAF" => "&You are deaf and can't talk.",
        "TALK_NOFACE" => "&You can't talk without your face.",
        _ => return None,
    })
}

fn known(topics: &Topics, id: &str) -> bool {
    topics.get(id).is_some() || built_in(id).is_some() || mission_topic(id).is_some()
}

/// One of several texts.
fn pick(rolls: &mut Option<Random>, count: usize) -> usize {
    let roll = |rolls: &mut Random| rolls.below(count as u64) as usize;
    rolls.as_mut().map_or(0, roll)
}

/// Going back leaves all adjacent topics of one kind. These are the names of
/// topic_category in BN, so topics with a similar name go back one by one.
fn category(topic: &str) -> Option<u8> {
    Some(match topic {
        "TALK_MISSION_START"
        | "TALK_MISSION_DESCRIBE"
        | "TALK_MISSION_DESCRIBE_URGENT"
        | "TALK_MISSION_OFFER"
        | "TALK_MISSION_ACCEPTED"
        | "TALK_MISSION_REJECTED"
        | "TALK_MISSION_ADVICE"
        | "TALK_MISSION_INQUIRE"
        | "TALK_MISSION_SUCCESS"
        | "TALK_MISSION_SUCCESS_LIE"
        | "TALK_MISSION_FAILURE"
        | "TALK_MISSION_REWARD"
        | "TALK_MISSION_END" => 1,
        "TALK_SHARE_EQUIPMENT" | "TALK_GIVE_EQUIPMENT" | "TALK_DENY_EQUIPMENT" => 2,
        "TALK_SUGGEST_FOLLOW" | "TALK_AGREE_FOLLOW" | "TALK_DENY_FOLLOW" => 3,
        "TALK_TRAIN" | "TALK_TRAIN_START" | "TALK_TRAIN_FORCE" => 6,
        "TALK_FRIEND" | "TALK_GIVE_ITEM" | "TALK_USE_ITEM" => 9,
        _ => return None,
    })
}

fn mission_topic(topic: &str) -> Option<MissionTopic> {
    use MissionTopic::*;
    Some(match topic.strip_prefix("TALK_MISSION_")? {
        "DESCRIBE" | "DESCRIBE_URGENT" => Describe,
        "OFFER" => Offer,
        "ACCEPTED" => Accepted,
        "REJECTED" => Rejected,
        "ADVICE" => Advice,
        "INQUIRE" => Inquire,
        "SUCCESS" => Success,
        "SUCCESS_LIE" => SuccessLie,
        "FAILURE" => Failure,
        _ => return None,
    })
}

/// A resident and what the open topic is about, for testing conditions.
struct Scene<'w, 'd> {
    world: &'w World<'d>,
    topics: &'w Topics,
    npc: &'w Npc,
    quest: Option<usize>,
    item: Option<&'w str>,
    /// The roll of the open topic. Before a conversation everybody shows the
    /// first variant of a text.
    roll: Option<u64>,
    /// Set while finding out what the open topic says and offers.
    before: Option<&'w Before>,
    traits: Rc<OnceCell<BTreeSet<String>>>,
    ready: Rc<OnceCell<bool>>,
    accept: Rc<RefCell<BTreeMap<usize, bool>>>,
}

/// One reply on offer and what it needs beyond its record.
struct Choice<'w> {
    reply: Cow<'w, Reply>,
    text: Speech,
    trial: Option<(Option<TalkTrial>, u8)>,
    locked: Option<TalkLock>,
    quest: Option<usize>,
    item: Option<String>,
}

impl Reply {
    fn plain(text: String, next: &str) -> Self {
        Self {
            text: Wording {
                when: Condition::Always,
                yes: text,
                no: String::new(),
            },
            when: Condition::Always,
            switch: None,
            trial: None,
            success: Outcome {
                next: next.to_owned(),
                ..Outcome::default()
            },
            failure: Outcome::default(),
        }
    }

    /// BN settles a boast about a kill by the trial for the whole report.
    fn boasts(&self) -> bool {
        let lies = self
            .trial
            .as_ref()
            .is_some_and(|t| matches!(t.kind, TrialKind::Lie));
        let mut effects = self.success.effects.iter();
        lies && effects.any(|e| matches!(e, Effect::Report))
    }
}

impl<'w, 'd> Scene<'w, 'd> {
    fn talk(&self) -> Option<&'w Talk> {
        self.npc.features.talk.as_ref()
    }

    fn rewards(&self) -> Option<&'w ResidentRewards> {
        self.world.mission_rewards()?.residents.get(&self.npc.id)
    }

    fn quest(&self) -> Option<(usize, &'w Quest)> {
        let index = self.quest?;
        Some((index, self.npc.quests().nth(index)?))
    }

    fn variable(&self, who: Who, key: &str) -> Option<&'w str> {
        if let Some(past) = self.past(who).and_then(|past| past.vars.get(key)) {
            return past.as_deref();
        }
        self.world.talk_variable(self.npc.id, who, key)
    }

    fn past(&self, who: Who) -> Option<&'w Past> {
        self.before.map(|before| match who {
            Who::Player => &before.player,
            Who::Resident => &before.resident,
        })
    }

    fn traits(&self) -> &BTreeSet<String> {
        self.traits.get_or_init(|| {
            let mut traits = self.world.resident_traits(self.npc);
            if self.npc.template == super::random::OPENER && self.world.scenario_origin().is_some()
            {
                traits.insert("NPC_STARTING_NPC".into());
            }
            traits
        })
    }

    fn man(&self) -> bool {
        self.world.resident_is_man(self.npc)
    }

    fn jobs(&self, status: QuestStatus) -> impl Iterator<Item = usize> + 'w {
        let (w, npc) = (self.world, self.npc);
        let open = move |quest: &Quest| {
            quest.status == status
                && (status != QuestStatus::Offered
                    || w.mission_definition(&quest.id)
                        .is_some_and(|def| w.native_offer_available(quest, def)))
        };
        let quests = npc.quests().enumerate();
        quests.filter(move |(_, quest)| open(quest)).map(|(i, _)| i)
    }

    /// What to talk about when no mission was picked: an offer first.
    fn next_job(&self) -> Option<usize> {
        let mut offers = self.jobs(QuestStatus::Offered);
        offers
            .next()
            .or_else(|| self.jobs(QuestStatus::Active).next())
    }

    /// Try the report on a copy: it needs the same items and the same place.
    fn ready(&self) -> bool {
        *self.ready.get_or_init(|| {
            let id = self.npc.id;
            let Some((index, quest)) = self.quest() else {
                return false;
            };
            let mut trial = self.world.clone();
            let skills = trial.all_skills();
            quest.status == QuestStatus::Active
                && !trial.mission_claim_exposed(id, index)
                && trial.npc_mut(id).select_quest(index).is_ok()
                && trial
                    .perform_npc(
                        id,
                        NpcAction::Complete { skills },
                        &mut NpcReport::default(),
                    )
                    .is_ok()
        })
    }

    fn regard(&self) -> Regard {
        let w = self.world;
        let id = &self.npc.id;
        let mut sum = Regard::default();
        let mut add = |trust: i32, fear: i32, value: i32, anger: i32| {
            sum.trust += i64::from(trust);
            sum.fear += i64::from(fear);
            sum.value += i64::from(value);
            sum.anger += i64::from(anger);
        };
        if let Some(o) = self.talk().map(|talk| talk.opinion) {
            add(o.trust, o.fear, o.value, o.anger);
        }
        if let Some(o) = &self.npc.native_contact {
            add(o.trust, o.fear, o.value, o.anger);
        }
        if let Some(o) = w.mission_opinions().and_then(|all| all.get(id)) {
            add(o.trust, o.fear, o.value, o.anger);
        }
        if let Some(o) = w.volunteer_opinions().and_then(|all| all.get(id)) {
            add(o.trust, o.fear, o.value, o.anger);
        }
        sum
    }

    /// Only an imported resident has a temper. The others are even-handed.
    fn aggression(&self) -> i64 {
        match self.instructor() {
            Some(Instructor::Saved(record)) => i64::from(record.aggression),
            _ => 0,
        }
    }

    /// Enough anger ends any friendship, as in npc::turned_hostile.
    fn angered(&self) -> bool {
        let regard = self.regard();
        regard.anger >= 20 + regard.fear - self.aggression()
    }

    fn instructor(&self) -> Option<&'w Instructor> {
        let data = &self.world.community.as_ref()?.data;
        let class = &data.templates().get(&self.npc.template)?.class;
        Some(&data.classes().get(class)?.instructor)
    }

    /// The factors with their weights, without a total. The data and an old
    /// save of BN may hold any number.
    fn weigh(&self, factors: &[(Factor, i32)]) -> i64 {
        let parts = factors.iter().filter(|(f, _)| *f != Factor::Total);
        parts.fold(0, |sum: i64, &(factor, by)| {
            sum.saturating_add(self.factor(factor).saturating_mul(by.into()))
        })
    }

    fn factor(&self, factor: Factor) -> i64 {
        let regard = self.regard();
        match factor {
            Factor::Anger => regard.anger,
            Factor::Fear => regard.fear,
            Factor::Trust => regard.trust,
            Factor::Value => regard.value,
            Factor::PosFear => regard.fear.max(0),
            Factor::Aggression => self.aggression(),
            Factor::Missions => {
                let w = self.world;
                let quests = self
                    .npc
                    .quests()
                    .filter(|q| q.status == QuestStatus::Active);
                let values = quests.filter_map(|q| Some(w.mission_definition(&q.id)?.value));
                (values.map(u64::from).sum::<u64>() / 1000).min(1000) as i64
            }
            Factor::Intimidation => self.world.force().into(),
            Factor::Altruism
            | Factor::Bravery
            | Factor::Collector
            | Factor::Total
            | Factor::Nothing => 0,
        }
    }

    /// The skill of a resident in conversation, as in talk_skill of BN.
    fn speech(&self) -> i32 {
        let Some(c) = self.world.community.as_ref() else {
            return 0;
        };
        let seed = c.teacher_seed.unwrap_or(0);
        let (intelligence, perception) = self
            .instructor()
            .map_or((8, 8), |i| i.stats(seed, self.npc.id));
        let speech = c
            .teacher_levels(self.npc)
            .and_then(|mut rows| rows.find(|(id, ..)| *id == "speech"))
            .map_or(0, |row| row.2);
        i32::from(intelligence) + i32::from(perception) + 3 * i32::from(speech)
    }

    fn chance(&self, reply: &Reply) -> Option<(Option<TalkTrial>, u8)> {
        let trial = reply.trial.as_ref()?;
        let w = self.world;
        let regard = self.regard();
        let (kind, score, liking) = match &trial.kind {
            TrialKind::Condition(when) => (None, if self.surely(when) { 100 } else { 0 }, 0),
            TrialKind::Lie => (
                Some(TalkTrial::Lie),
                w.eloquence() - self.speech() + w.mission_lie_modifier(),
                regard.trust * 3,
            ),
            TrialKind::Persuade => (
                Some(TalkTrial::Persuade),
                w.eloquence() - self.speech() / 2 + w.social_bonus(super::Approach::Persuade),
                regard.trust * 2 + regard.value,
            ),
            TrialKind::Intimidate => (
                Some(TalkTrial::Intimidate),
                w.force() - w.resident_force(self.npc)
                    + w.social_bonus(super::Approach::Intimidate),
                regard.fear * 2,
            ),
        };
        let sure = self.surely(&Condition::Trait {
            who: Who::Player,
            any: vec!["DEBUG_MIND_CONTROL".to_owned()],
        });
        let lesson = self.lesson_trial(reply);
        let chance = if let Some(chance) = lesson {
            i64::from(chance)
        } else if sure {
            100
        } else {
            let base = i64::from(score) + i64::from(trial.difficulty) + liking;
            base.saturating_add(self.weigh(&trial.modifiers))
        };
        Some((kind, chance.clamp(0, 100) as u8))
    }

    /// The private lesson of an ally has a trial and an account of its own.
    /// A reply that asks for it rolls that one, or the lesson screen would
    /// ask again.
    fn lesson_trial(&self, reply: &Reply) -> Option<u8> {
        let w = self.world;
        if !w.in_wave(gates::NPC_DIALOGUE_UI)
            || reply.trial.is_none()
            || reply.success.next != "TALK_TRAIN"
            || w.steps(&reply.success) > 0
            || w.steps(&reply.failure) > 0
        {
            return None;
        }
        let offer = w.private_training(self.npc.id)?;
        (offer.route == TrainingRoute::Ally && offer.blocked.is_none())
            .then_some(offer.chance)
            .flatten()
    }

    /// The line a resident says. The roll decides between its variants.
    fn say(&self, topic: &str) -> Speech {
        let mut rolls = self.roll.map(Random);
        let mut phrases = Vec::new();
        if let Some(topic) = self.topics.get(topic) {
            self.compose(&topic.line, &mut rolls, &mut phrases);
        }
        if phrases.is_empty() {
            phrases.extend(self.native_line(topic));
        }
        Speech {
            speaker: Some(self.npc.name.clone()),
            ..self.expand(phrases, &mut rolls)
        }
    }

    fn native_line(&self, topic: &str) -> Option<Phrase> {
        let data = &self.world.community.as_ref()?.data;
        let class = data
            .classes()
            .get(&data.templates().get(&self.npc.template)?.class)?;
        if topic == "TALK_DESCRIBE_MISSION" {
            return Some(match self.npc.duty {
                Duty::Guard if class.shop.is_some() => "I run the shop here.".into(),
                Duty::Guard => Phrase {
                    text: "Currently, I'm guarding this location.  Overall, %s".to_owned(),
                    words: vec![(
                        "%s".to_owned(),
                        Word::Phrase(class.description.as_str().into()),
                    )],
                },
                _ => class.description.as_str().into(),
            });
        }
        if let Some(part) = mission_topic(topic) {
            let def = self.world.mission_definition(&self.quest()?.1.id)?;
            let line = def.mission_line(part)?;
            return Some(self.world.mission_phrase(line));
        }
        built_in(topic).map(Phrase::from)
    }

    fn compose(&self, line: &Line, rolls: &mut Option<Random>, out: &mut Vec<Phrase>) {
        match line {
            Line::Nothing => (),
            Line::Text(text) if text.is_empty() => (),
            Line::Text(text) => out.push(text.as_str().into()),
            Line::Any(lines) if lines.is_empty() => (),
            Line::Any(lines) => {
                let pick = pick(rolls, lines.len());
                self.compose(&lines[pick], rolls, out);
            }
            Line::All(lines) => {
                for line in lines {
                    self.compose(line, rolls, out);
                }
            }
            Line::If { when, yes, no } => {
                self.compose(if self.surely(when) { yes } else { no }, rolls, out);
            }
        }
    }

    /// Replace the tags of BN. A snippet can hold more of them.
    fn expand(&self, mut phrases: Vec<Phrase>, rolls: &mut Option<Random>) -> Speech {
        let mut left = 256;
        for phrase in &mut phrases {
            self.fill(phrase, rolls, &mut left);
        }
        Speech {
            phrases,
            woman: !self.man(),
            speaker: Some(String::new()),
        }
    }

    /// A phrase that has its words already keeps them, and only their other
    /// tags are open.
    fn fill(&self, phrase: &mut Phrase, rolls: &mut Option<Random>, left: &mut u16) {
        let mut known = std::mem::take(&mut phrase.words);
        let mut from = 0;
        while *left > 0 {
            let Some(at) = speech::tag(&phrase.text, from) else {
                break;
            };
            from = at.end;
            let tag = &phrase.text[at];
            let mut word = if let Some(index) = known.iter().position(|(name, _)| name == tag) {
                known.remove(index).1
            } else {
                *left -= 1;
                self.tag(tag, rolls)
            };
            if let Word::Phrase(phrase) = &mut word {
                self.fill(phrase, rolls, left);
            }
            phrase.words.push((tag.to_owned(), word));
        }
        for (_, word) in &mut known {
            if let Word::Phrase(phrase) = word {
                self.fill(phrase, rolls, left);
            }
        }
        phrase.words.extend(known);
    }

    fn tag(&self, tag: &str, rolls: &mut Option<Random>) -> Word {
        if let Some(lines) = self.topics.snippets(tag).filter(|lines| !lines.is_empty()) {
            return Word::Phrase(lines[pick(rolls, lines.len())].as_str().into());
        }
        let w = self.world;
        let name = &tag[1..tag.len() - 1];
        let own = |text: &str| Word::Name(text.to_owned());
        let said = |text: &str| Word::Phrase(text.into());
        let variable = |who, key: &str| own(self.variable(who, key).unwrap_or("????"));
        if let Some(rest) = name.strip_prefix("utalk_var_") {
            return variable(Who::Player, &format!("npctalk_var_{rest}"));
        }
        if name.starts_with("npctalk_var_") {
            return variable(Who::Resident, name);
        }
        let item = |id: Option<&str>| {
            let def = id.and_then(|id| w.map.catalog().item_definition(id));
            def.map_or_else(
                || own("????"),
                |def| Word::Item(def.id.clone(), def.name.clone()),
            )
        };
        let weapon = |held: Option<crate::Item>| {
            held.map_or_else(|| said("fists"), |kind| item(Some(w.item_id(kind))))
        };
        let price = |all: bool| {
            let count = |id| {
                if all {
                    w.carried_total(id)
                } else {
                    w.pack_size(id).into()
                }
            };
            let cents = self.item.map_or(0, |id| w.bulk_price(id, count(id)));
            Word::Name(format!("${}.{:02}", cents / 100, cents % 100))
        };
        match name {
            "u_name" => said("survivor"),
            "npc_name" => own(&self.npc.name),
            "yrwp" => weapon(w.weapon()),
            "mywp" => weapon(w.resident_weapon(self.npc).map(|it| it.kind)),
            "ammo" => said("ammo"),
            "current_activity" => said("doing this and that"),
            "punc" => own([".", "…", "!"][pick(rolls, 3)]),
            "mypronoun" => said(if self.man() { "He" } else { "She" }),
            "topic_item" => item(self.item),
            "topic_item_price" => price(false),
            "topic_item_your_total_price" => price(true),
            "interval" => match w.restock_in(self.npc.id) {
                Some(moves) => own(&restock_interval(moves)),
                None => said("a long while"),
            },
            _ => own("????"),
        }
    }

    fn choices(&self, topic: &str) -> Vec<Choice<'w>> {
        let mut out: Vec<Choice<'w>> = Vec::new();
        let mut matched = false;
        let found = self.topics.get(topic);
        for reply in found.into_iter().flat_map(|t| &t.replies) {
            self.offer(reply, None, &mut matched, |choice| out.push(choice));
        }
        for repeat in found.into_iter().flat_map(|t| &t.repeats) {
            for item in self.repeated(repeat) {
                self.offer(&repeat.reply, Some(item), &mut matched, |choice| {
                    out.insert(0, choice);
                });
            }
        }
        if !found.is_some_and(|t| t.alone) {
            self.add_missions(topic, &mut out);
        }
        // Several replies that wait for the same missing part look alike.
        let mut seen = BTreeSet::new();
        out.retain(|c| {
            c.locked.is_none() || seen.insert((c.text.text(), format!("{:?}", c.locked)))
        });
        if !out.iter().any(|c| c.locked.is_none()) {
            out.push(self.choice(
                Cow::Owned(Reply::plain("Bye.".to_owned(), DONE)),
                None,
                None,
            ));
        }
        out
    }

    /// BN puts the listed items in the order of the data, then one reply for
    /// each carried item of a category. Every one goes in front of the list.
    /// Earlier campaigns merge and sort them.
    fn repeated(&self, repeat: &topics::Repeat) -> Vec<String> {
        let w = self.world;
        let new = w.in_wave(gates::NPC_DIALOGUE_UI);
        if repeat.theirs {
            if new {
                let stock = &self.npc.stock;
                let listed = repeat.items.iter();
                return listed
                    .filter(|id| stock.contains_key(*id))
                    .cloned()
                    .collect();
            }
            let goods = self.npc.stock.keys();
            return goods
                .filter(|&id| repeat.items.contains(id))
                .cloned()
                .collect();
        }
        let carried = w.instances().filter(|it| it.position.is_none());
        let goods = carried.map(|it| {
            let outer = w.item_id(it.kind);
            let inside = w.contents(it.id).map(|inside| w.item_id(inside.kind));
            let food = repeat.categories.contains("food") && w.food_for_npc(it.id).is_some();
            (outer, inside.unwrap_or(outer), food)
        });
        if new {
            // BN finds a listed item as a vessel and as its contents.
            let goods: Vec<_> = goods.collect();
            let listed = repeat.items.iter();
            let listed = listed.filter(|&id| {
                let found = |&(outer, kind, _): &(&str, &str, bool)| outer == id || kind == id;
                goods.iter().any(found)
            });
            let kinds = goods.iter().filter(|good| good.2).map(|good| good.1);
            return listed.cloned().chain(kinds.map(str::to_owned)).collect();
        }
        let goods = goods.filter_map(|(_, id, food)| {
            (food || repeat.items.iter().any(|item| item == id)).then_some(id)
        });
        let goods: BTreeSet<&str> = goods.collect();
        goods.into_iter().map(str::to_owned).collect()
    }

    fn offer(
        &self,
        reply: &'w Reply,
        item: Option<String>,
        matched: &mut bool,
        put: impl FnOnce(Choice<'w>),
    ) {
        if reply.switch.is_some() && *matched {
            return;
        }
        let known = self.holds(&reply.when);
        if known == Ok(false) {
            return;
        }
        *matched |= known == Ok(true) && reply.switch == Some(Switch::Case);
        let locked = known
            .err()
            .map(|name| TalkLock::Unsupported(name.to_owned()));
        put(self.choice(Cow::Borrowed(reply), item, locked));
    }

    fn choice(
        &self,
        reply: Cow<'w, Reply>,
        item: Option<String>,
        locked: Option<TalkLock>,
    ) -> Choice<'w> {
        let scene = Scene {
            item: item.as_deref().or(self.item),
            // BN words and rolls a reply after the resident has acted.
            before: None,
            traits: self.traits.clone(),
            ready: self.ready.clone(),
            accept: self.accept.clone(),
            ..*self
        };
        let text = if scene.surely(&reply.text.when) {
            &reply.text.yes
        } else {
            &reply.text.no
        };
        let text = scene.expand(vec![text.as_str().into()], &mut self.roll.map(Random));
        Choice {
            text,
            trial: scene.chance(&reply),
            locked: locked.or_else(|| scene.lock(&reply)),
            quest: None,
            item: item.or_else(|| self.item.map(str::to_owned)),
            reply,
        }
    }

    fn lock(&self, reply: &Reply) -> Option<TalkLock> {
        if self.npc.distant_chat() {
            return self.distant_lock(reply);
        }
        let id = self.npc.id;
        if reply.boasts() {
            let chance = self
                .quest
                .and_then(|i| self.world.mission_claim_chance(id, i));
            return chance.is_none().then_some(TalkLock::MissionUnavailable);
        }
        let ends = reply.trial.as_ref().map(|_| &reply.failure);
        std::iter::once(&reply.success).chain(ends).find_map(|out| {
            self.world
                .outcome_lock(id, out, self.item)
                .or_else(|| self.mission_lock(out))
                .or_else(|| self.topic_lock(&out.next))
        })
    }

    fn mission_lock(&self, out: &Outcome) -> Option<TalkLock> {
        if let Some(lock) = self.closing_lock(out) {
            return Some(lock);
        }
        let accepts = out.effects.iter().any(|e| matches!(e, Effect::Accept));
        let fails = out.effects.iter().any(|e| matches!(e, Effect::Fail));
        if !accepts && !fails {
            return None;
        }
        let able = self.quest().is_some_and(|(index, quest)| {
            if fails {
                return quest.status == QuestStatus::Active;
            }
            if let Some(&cached) = self.accept.borrow().get(&index) {
                return cached;
            }
            let mut trial = self.world.clone();
            let ok = trial.npc_mut(self.npc.id).select_quest(index).is_ok()
                && trial
                    .perform_npc(self.npc.id, NpcAction::Accept, &mut NpcReport::default())
                    .is_ok();
            self.accept.borrow_mut().insert(index, ok);
            ok
        });
        (!able).then_some(TalkLock::MissionUnavailable)
    }

    /// BN takes the goods of a job at the report. CRT takes them when the
    /// job closes, so they can be gone by then.
    fn closing_lock(&self, out: &Outcome) -> Option<TalkLock> {
        let closes = |e: &Effect| matches!(e, Effect::Clear | Effect::Reward);
        let (_, quest) = self.quest()?;
        // A closed job is booked already, and the reply only leaves the topic.
        if !out.effects.iter().any(closes) || quest.status != QuestStatus::Active || self.ready() {
            return None;
        }
        let goal = self
            .world
            .mission_definition(&quest.id)
            .map(|def| &def.goal);
        Some(match goal {
            Some(Goal::Item { item, count })
                if self.world.carried_count(item) < u64::from(*count) =>
            {
                TalkLock::Items {
                    item: item.clone(),
                    count: *count,
                }
            }
            _ => TalkLock::MissionUnavailable,
        })
    }

    /// A topic must exist, and what it does at once must be possible.
    fn topic_lock(&self, next: &str) -> Option<TalkLock> {
        if matches!(next, DONE | BACK | "TALK_TRAIN") {
            return None;
        }
        let Some(topic) = self.topics.get(next) else {
            return Some(TalkLock::Unsupported(next.to_owned()));
        };
        topic
            .openers
            .iter()
            .filter(|opener| self.opens(opener) != Ok(false))
            .find_map(|opener| self.world.outcome_lock(self.npc.id, &opener.act, self.item))
    }

    fn opens<'a>(&self, opener: &'a topics::Opener) -> conditions::Truth<'a> {
        let once = opener.once.as_deref();
        if once.is_some_and(|key| self.variable(Who::Player, key) == Some("yes")) {
            return Ok(false);
        }
        self.holds(&opener.when)
    }

    fn add_missions(&self, topic: &str, out: &mut Vec<Choice<'w>>) {
        let (status, next, one) = match topic {
            "TALK_MISSION_LIST" => (
                QuestStatus::Offered,
                "TALK_MISSION_OFFER",
                "Tell me about it.",
            ),
            "TALK_MISSION_LIST_ASSIGNED" => {
                (QuestStatus::Active, "TALK_MISSION_INQUIRE", "I have news.")
            }
            _ => return,
        };
        let jobs: Vec<usize> = self.jobs(status).collect();
        for &index in &jobs {
            let quest = self.npc.quests().nth(index).expect("listed");
            let name = self
                .world
                .mission_definition(&quest.id)
                .map(|def| &def.name);
            let text = match name {
                Some(name) if jobs.len() > 1 => name.clone(),
                _ => one.to_owned(),
            };
            let mut choice = self.choice(Cow::Owned(Reply::plain(text, next)), None, None);
            choice.quest = Some(index);
            if status == QuestStatus::Offered {
                out.insert(0, choice);
            } else {
                out.push(choice);
            }
        }
        // BN has no "Bye." after the offers: the topic has its own way out.
        if status == QuestStatus::Offered && !self.world.in_wave(gates::NPC_DIALOGUE_UI) {
            out.push(self.choice(
                Cow::Owned(Reply::plain("Bye.".to_owned(), DONE)),
                None,
                None,
            ));
        }
    }

    /// The topics a new conversation starts with, the one on screen last.
    fn openings(&self, base: &str) -> (Vec<String>, Option<usize>) {
        let first = self.talk().and_then(|t| t.first.as_deref()).unwrap_or(base);
        let mut stack = vec![first.to_owned()];
        let mut quest = None;
        // An escort walks along too, but keeps the topics of their own.
        let companion = self.npc.duty == Duty::Follow && self.world.is_ally(self.npc);
        if companion && known(self.topics, "TALK_FRIEND") {
            stack.push("TALK_FRIEND".to_owned());
        }
        let urgent = |index: &usize| {
            let quest = self.npc.quests().nth(*index);
            quest.map_or((false, 0), |q| self.topics.urgency(&q.id))
        };
        // The hardest mission comes up first, an urgent one before that. A
        // mission without a difficulty is not worth a word unless it is urgent.
        let hardest = |status, counts: fn((bool, i32)) -> bool| {
            let jobs = self.jobs(status).filter(|i| counts(urgent(i)));
            jobs.max_by_key(|i| (urgent(i), std::cmp::Reverse(*i)))
        };
        if let Some(index) = hardest(QuestStatus::Offered, |(soon, hard)| soon && hard > 0) {
            stack.push("TALK_MISSION_DESCRIBE_URGENT".to_owned());
            quest = Some(index);
        }
        if let Some(index) = hardest(QuestStatus::Active, |(soon, hard)| soon || hard > 0) {
            stack.push("TALK_MISSION_INQUIRE".to_owned());
            quest = Some(index);
        }
        if first != DONE && !known(self.topics, first) {
            stack[0] = self.mood().to_owned();
        }
        let w = self.world;
        let worn = |flag: &str| {
            let worn = w.worn_armor_ids().filter_map(|id| w.instance(id));
            worn.filter_map(|it| w.item_definition(it.kind))
                .any(|def| def.flags.contains(flag))
        };
        let costume = ["foodperson_mask", "foodperson_mask_on"];
        let covered = || {
            costume
                .iter()
                .any(|id| self.surely(&Condition::Wearing((*id).to_owned())))
        };
        let faceless = Condition::Trait {
            who: Who::Player,
            any: vec!["PROF_FOODP".to_owned()],
        };
        if w.has_mutation("DEAF") || worn("DEAF") {
            stack.push("TALK_DEAF".to_owned());
        } else if self.surely(&faceless) && !covered() {
            stack.push("TALK_NOFACE".to_owned());
        }
        (stack, quest)
    }

    /// What a stranger without a topic makes of the player, as in
    /// pick_talk_topic with an even temper.
    fn mood(&self) -> &'static str {
        let regard = self.regard();
        let aggression = self.aggression();
        if aggression > regard.fear.max(0) {
            "TALK_STRANGER_AGGRESSIVE"
        } else if regard.fear > 0 {
            "TALK_STRANGER_SCARED"
        } else if regard.fear * 2 > regard.trust {
            "TALK_STRANGER_WARY"
        } else if regard.trust > regard.fear {
            "TALK_STRANGER_FRIENDLY"
        } else {
            "TALK_STRANGER_NEUTRAL"
        }
    }

    fn view(&self, open: &Open) -> TalkView {
        let warns = self.world.in_wave(gates::NPC_DIALOGUE_UI);
        let replies = self.choices(&open.topic).into_iter().map(|c| {
            let risk = if warns && c.locked.is_none() {
                self.risk(&c.reply, c.trial.map(|(_, chance)| chance))
            } else {
                Default::default()
            };
            TalkReply {
                text: c.text.text(),
                speech: c.text,
                trial: c.trial.and_then(|(kind, chance)| Some((kind?, chance))),
                locked: c.locked,
                hostile: risk.hostile,
                helpless: risk.helpless,
            }
        });
        let speech = self.say(&open.topic);
        TalkView {
            topic: open.topic.clone(),
            line: speech.text(),
            speech,
            replies: replies.collect(),
            visit: open.roll,
        }
    }
}

impl CommunityCatalog {
    /// Every text of a [`Speech`] that a conversation or a mission can have.
    pub fn speech_texts(&self) -> BTreeSet<&str> {
        let mut all: BTreeSet<&str> = speech::WORDS.into();
        self.0.topics.texts(&mut |text| {
            all.insert(text);
        });
        all.extend(self.0.greetings.values().map(String::as_str));
        all.extend(self.0.mission_snippets.values().map(String::as_str));
        all.extend(self.classes().values().map(|c| c.description.as_str()));
        for job in self.missions().values() {
            all.extend([job.name.as_str(), job.description.as_str()]);
            all.extend(job.dialogue().into_values());
        }
        all.remove("");
        all
    }

    /// How many talk topics the data has.
    pub fn topic_count(&self) -> usize {
        self.0.topics.len()
    }

    /// The BN names of the conditions and effects that lock a reply.
    pub fn unsupported_talk(&self) -> (BTreeSet<&str>, BTreeSet<&str>) {
        self.0.topics.unsupported()
    }
}

impl Npc {
    pub(super) fn talk_opinion(&self) -> TalkOpinion {
        let talk = self.features.talk.as_ref();
        talk.map_or_else(TalkOpinion::default, |talk| talk.opinion)
    }

    /// The moment until which a conversation put off all lessons.
    pub(super) fn refuses_lessons_until(&self) -> u64 {
        let talk = self.features.talk.as_ref();
        let refusal = talk.and_then(|talk| talk.effects.get(REFUSED_LESSON));
        refusal.map_or(0, |until| until.unwrap_or(u64::MAX))
    }
}

impl<'d> World<'d> {
    fn scene(&self, id: u32) -> Option<Scene<'_, 'd>> {
        let npc = self.npc(id)?;
        let talk = npc.features.talk.as_ref();
        let open = talk.and_then(|t| t.open.last());
        let mut scene = Scene {
            world: self,
            topics: &self.community.as_ref()?.data.0.topics,
            npc,
            quest: talk.and_then(|t| t.quest),
            item: open.and_then(|open| open.item.as_deref()),
            roll: open.map(|open| open.roll),
            before: None,
            traits: Rc::new(OnceCell::new()),
            ready: Rc::new(OnceCell::new()),
            accept: Rc::new(RefCell::new(BTreeMap::new())),
        };
        scene.quest = scene.quest.or_else(|| scene.next_job());
        Some(scene)
    }

    /// The scene as it was when the resident spoke. What they did after that
    /// decides about the next line, not about this one and its replies.
    fn spoken_scene(&self, id: u32) -> Option<Scene<'_, 'd>> {
        let mut scene = self.scene(id)?;
        scene.before = scene.talk().map(|talk| &talk.before);
        Some(scene)
    }

    /// The open conversation with a resident, if there is one.
    pub fn conversation(&self, id: u32) -> Option<TalkView> {
        let talk = self.npc(id)?.features.talk.as_ref()?;
        let open = talk.open.last()?;
        if talk.distant && !self.can_chat_at_distance(id) {
            return None;
        }
        Some(self.spoken_scene(id)?.view(open))
    }

    /// What a resident thinks of the player for every reason together:
    /// trust, fear, value and anger. Reading it changes nothing.
    pub fn resident_opinion(&self, id: u32) -> Option<[i64; 4]> {
        let regard = self.scene(id)?.regard();
        Some([regard.trust, regard.fear, regard.value, regard.anger])
    }

    /// Exclude private traits, mission flags and inventory from a casual look.
    pub fn visible_resident_traits(&self, id: u32) -> Vec<&str> {
        let Some(scene) = self.scene(id) else {
            return Vec::new();
        };
        let learned = scene.talk().into_iter().flat_map(|t| &t.traits);
        let earned = scene.rewards().into_iter().flat_map(|r| &r.traits);
        let native = scene.npc.profile().into_iter().flat_map(|p| {
            p.mutations
                .iter()
                .filter(|(_, m)| m.current)
                .map(|(id, _)| id)
        });
        scene
            .traits()
            .iter()
            .chain(learned)
            .chain(earned)
            .chain(native)
            .filter_map(|id| self.map.catalog().mutation(id))
            .filter(|m| m.player_display && !m.name.is_empty() && m.traits.values.visibility > 0)
            .map(|m| m.id.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// BN TALK_SIZE_UP uses the observer's current attributes. Reading the
    /// same resident repeatedly must not draw from the simulation's RNG.
    pub fn size_up_resident(&self, id: u32) -> Option<SizeUp> {
        let scene = self.scene(id)?;
        let base = self.training().map_or(8, |t| t.stats.intelligence);
        let skill = 3 * i32::from(self.perception()) + i32::from(self.effective_intelligence(base));
        if skill <= 10 {
            return None;
        }
        let skill = if self.is_player_ally(id) {
            100
        } else {
            skill.min(100)
        };
        let seed = self.community.as_ref()?.teacher_seed.unwrap_or(0);
        let (int, per) = scene.instructor().map_or((8, 8), |i| i.stats(seed, id));
        let range = |value, scale| {
            let span = scale / skill;
            let low = value / span * span;
            low..low + span
        };
        let stats = [
            Some(range(i32::from(scene.npc.strength), 100)),
            (skill >= 40).then(|| range(self.resident_dexterity(id), 160)),
            (skill >= 50).then(|| range(i32::from(int), 200)),
            (skill >= 60).then(|| range(i32::from(per), 240)),
        ];
        let needs = &scene.npc.needs;
        let fatigue = (skill >= 100 - needs.fatigue / 10).then_some(needs.fatigue);
        let rates = self.map.catalog().needs_rates();
        let seconds = |amount: i32, rate: f32| {
            if skill == 100 && rate > 0.0 {
                Some((300.0 * amount as f32 / rate) as i64)
            } else {
                None
            }
        };
        let sleep_in = (191 >= needs.fatigue)
            .then(|| seconds(191 - needs.fatigue, rates.fatigue))
            .flatten();
        let food = skill == 100 && self.map.catalog().resident_food();
        let water_in = if !food {
            None
        } else if needs.thirst >= 120 {
            Some(0)
        } else {
            // Residents use a quarter of the human thirst rate.
            seconds(120 - needs.thirst, rates.thirst * 0.25).filter(|&s| s > 3600)
        };
        let hungry = food && needs.healthy_kcal - needs.stored_kcal >= 500;
        Some(SizeUp {
            stats,
            fatigue,
            sleep_in,
            water_in,
            hungry,
        })
    }

    /// The resident with whom the player is talking and can go on talking.
    pub fn talking_to(&self) -> Option<u32> {
        self.npcs()
            .find(|n| {
                self.conversing(n.id)
                    && if n.distant_chat() {
                        self.can_chat_at_distance(n.id)
                    } else {
                        self.can_talk(n.id).is_ok()
                    }
            })
            .map(|n| n.id)
    }

    /// The mission that the open conversation is about.
    pub fn talk_mission(&self, id: u32) -> Option<usize> {
        self.npc(id)?.features.talk.as_ref()?.quest
    }

    /// Whether the player has ever talked with this resident.
    pub fn has_met(&self, id: u32) -> bool {
        self.npc(id)
            .and_then(|n| n.features.talk.as_ref())
            .is_some_and(|talk| talk.met)
    }

    /// Whether a talk that starts at `first` can lead to a trade. Without a
    /// topic of their own, strangers use those of their mood, which all do.
    pub(super) fn topic_trades(&self, first: &str) -> bool {
        let topics = self.community.as_ref().map(|c| &c.data.0.topics);
        first != DONE && topics.is_some_and(|t| !known(t, first) || t.trades(first))
    }

    /// Whether the talk of this resident can lead to a trade.
    pub(super) fn talk_trades(&self, npc: &Npc) -> bool {
        let talk = npc.features.talk.as_ref();
        let first = talk.and_then(|talk| talk.first.as_deref());
        let first = first.or_else(|| self.speaker_topic(npc.id).ok());
        first.is_some_and(|first| self.topic_trades(first))
    }

    /// What the resident says now, or would say first.
    pub(super) fn talk_greeting(&self, id: u32, base: &str) -> Option<Speech> {
        if !self.in_wave(WAVE) {
            return None;
        }
        let mut scene = self.spoken_scene(id)?;
        let line = if let Some(open) = scene.talk().and_then(|t| t.open.last()) {
            scene.say(&open.topic)
        } else {
            let (stack, quest) = scene.openings(base);
            scene.quest = quest.or(scene.quest);
            scene.say(stack.last()?)
        };
        (!line.is_empty()).then_some(line)
    }

    /// Start, continue or break off a conversation. Returns whether it took a
    /// turn: greetings, trials and deeds do, following the talk does not.
    pub(super) fn converse(
        &mut self,
        id: u32,
        action: &NpcAction,
        report: &mut NpcReport,
    ) -> Result<bool> {
        ensure!(
            self.in_wave(WAVE),
            "conversations need the rules of wave {WAVE}"
        );
        ensure!(
            !self.npc(id).is_some_and(Npc::distant_chat),
            "finish the distant conversation first"
        );
        let open = |w: &Self| w.conversing(id);
        let busy = match action {
            NpcAction::Open => {
                if open(self) {
                    return Ok(false);
                }
                let base = self.npc_topic(id)?.to_owned();
                self.open_topics(id, &base)?;
                self.run_openers(id, report)?;
                true
            }
            NpcAction::Leave => {
                self.talk_mut(id).open.clear();
                false
            }
            NpcAction::Reply(index) => {
                ensure!(open(self), "no open conversation");
                self.answer(id, *index, report)?
            }
            _ => bail!("not a part of a conversation"),
        };
        let ended = !open(self);
        report.talk.get_or_insert_with(TalkStep::default).ended = ended;
        self.trim_talk(id);
        Ok(busy)
    }

    /// Somebody who joined the player or lives in a camp, as in npc::is_ally.
    /// Guard duty does not end that. An escort for one mission never joined.
    pub(in crate::world) fn is_ally(&self, npc: &Npc) -> bool {
        let state = self.community.as_ref().map(|c| &c.state);
        npc.alive()
            && !npc.hostile
            && (matches!(npc.duty, Duty::Settled | Duty::Forage)
                || npc.faction == "your_followers"
                || state.is_some_and(|state| state.recruited(npc.id)))
    }

    /// An ally, or anybody who walks with the player, as in npc::is_friendly.
    fn is_friend(&self, npc: &Npc) -> bool {
        self.is_ally(npc) || npc.alive() && !npc.hostile && npc.duty == Duty::Follow
    }

    fn conversing(&self, id: u32) -> bool {
        self.npc(id)
            .and_then(|n| n.features.talk.as_ref())
            .is_some_and(|talk| !talk.open.is_empty())
    }

    fn open_topics(&mut self, id: u32, base: &str) -> Result<()> {
        // Nobody holds two conversations at once.
        let others: Vec<u32> = self
            .npcs()
            .map(|n| n.id)
            .filter(|&n| self.conversing(n))
            .collect();
        for other in others {
            self.talk_mut(other).open.clear();
            self.trim_talk(other);
        }
        let data = self
            .community
            .as_ref()
            .context("community disabled")?
            .data
            .clone();
        let scene = self.scene(id).context("no resident to talk to")?;
        let (mut stack, quest) = scene.openings(base);
        // BN `NPCATT_RECOVER_GOODS` talks about the goods first.
        if self.goods_wanted_by() == Some(id) {
            stack.push("TALK_STOLE_ITEM".to_owned());
        }
        let talk = self.talk_mut(id);
        talk.met = true;
        talk.quest = quest;
        let willing = stack
            .last()
            .is_some_and(|topic| known(&data.0.topics, topic));
        ensure!(willing, "this resident does not want to talk");
        for topic in stack.into_iter().filter(|topic| topic != DONE) {
            self.push_topic(id, topic, None);
        }
        Ok(())
    }

    fn answer(&mut self, id: u32, index: usize, report: &mut NpcReport) -> Result<bool> {
        let (topic, scene) = self
            .npc(id)
            .and_then(|n| n.features.talk.as_ref()?.open.last())
            .zip(self.spoken_scene(id))
            .context("no open conversation")?;
        let mut choices = scene.choices(&topic.topic);
        ensure!(index < choices.len(), "no such reply");
        let choice = choices.swap_remove(index);
        if let Some(lock) = choice.locked {
            bail!("{lock}");
        }
        let reply = choice.reply.into_owned();
        let (item, chance) = (choice.item, choice.trial.map(|(_, chance)| chance));
        let quest = choice.quest.or(scene.quest);
        self.talk_mut(id).quest = quest;
        if reply.boasts() {
            self.boast(id, report)?;
            self.turn_hostile(id);
            self.run_openers(id, report)?;
            return Ok(true);
        }
        let lesson = self
            .scene(id)
            .is_some_and(|scene| scene.lesson_trial(&reply).is_some());
        let success = match chance {
            Some(_) if lesson => {
                self.request_training(id)?;
                let account = self.training_accounts().and_then(|all| all.get(&id));
                account
                    .and_then(|a| a.last_request)
                    .is_some_and(|r| r.success)
            }
            _ => chance.map_or(true, |chance| self.try_talk(chance)),
        };
        if chance.is_some() {
            report.talk.get_or_insert_with(TalkStep::default).success = Some(success);
        }
        let out = if success {
            &reply.success
        } else {
            &reply.failure
        };
        self.apply_outcome(id, out, item.as_deref(), report)?;
        self.core_dialogue_callback(&out.next);
        let redirect = self.lua_redirect(id, &out.next);
        let next = redirect.as_deref().unwrap_or(&out.next);
        let mut busy = chance.is_some() || out.acts();
        let parting = self.parting_words(id, next, item.as_deref());
        if self.turn_hostile(id) {
            // Nobody trades with an enemy, and the next topic never comes up.
            let step = report.talk.get_or_insert_with(TalkStep::default);
            step.menu = None;
            step.parting = parting.as_ref().map(Speech::text);
            step.parting_speech = parting.unwrap_or_default();
            return Ok(busy);
        }
        if next == "TALK_TRAIN" {
            // The lessons have a screen of their own. The topic stays open.
            report.talk.get_or_insert_with(TalkStep::default).menu = Some(TalkMenu::Train);
        } else {
            self.follow_topic(id, next, item);
        }
        busy |= self.run_openers(id, report)?;
        Ok(busy)
    }

    /// The topic that a Lua mod answers with instead, if it is one to go to.
    fn lua_redirect(&mut self, _id: u32, _next: &str) -> Option<String> {
        #[cfg(feature = "lua")]
        if let Some(topic) = self.lua_dialogue_next(_id, _next) {
            let data = self.community.as_ref()?.data.clone();
            if matches!(topic.as_str(), DONE | BACK | "TALK_TRAIN") || known(&data.0.topics, &topic)
            {
                return Some(topic);
            }
            self.lua_dialogue_unknown(&topic);
        }
        None
    }

    /// CRT books a false report and its payment in one step. Both end the
    /// matter, so the talk goes on where it was before.
    fn boast(&mut self, id: u32, report: &mut NpcReport) -> Result<()> {
        self.for_mission(id, NpcAction::ClaimVictory, report)?;
        let success = report.claim.as_ref().is_some_and(|claim| claim.success);
        report.talk.get_or_insert_with(TalkStep::default).success = Some(success);
        self.talk_mut(id).quest = None;
        let hostile = self.npc(id).is_some_and(|n| n.hostile);
        self.follow_topic(id, if hostile { DONE } else { BACK }, None);
        Ok(())
    }

    fn try_talk(&mut self, chance: u8) -> bool {
        let success = chance == 100 || self.talk_rolls().below(100) < u64::from(chance);
        let practice = u32::from(100 - chance) / if success { 10 } else { 7 };
        if practice > 0 {
            self.practice("speech", practice, 10);
        }
        success
    }

    /// BN shows the next topic when a reply makes an enemy by its effect alone,
    /// and nothing more when it is the anger. CRT ends the talk in both cases
    /// and keeps the line of that topic.
    fn parting_words(&mut self, id: u32, next: &str, item: Option<&str>) -> Option<Speech> {
        let roll = {
            let scene = self.scene(id)?;
            let speaks = scene.npc.alive() && scene.npc.hostile && !scene.angered();
            if !speaks || matches!(next, DONE | BACK | "TALK_TRAIN") {
                return None;
            }
            self.talk_rolls().next()
        };
        let mut scene = self.scene(id)?;
        (scene.roll, scene.item) = (Some(roll), item);
        let line = scene.say(next);
        (!line.is_empty()).then_some(line)
    }

    /// BN asks for the anger after every reply and every effect of a line, but
    /// not when a talk opens. Returns whether that, an effect or the death of
    /// the resident ended the talk.
    fn turn_hostile(&mut self, id: u32) -> bool {
        let Some(scene) = self.scene(id) else {
            return false;
        };
        if !scene.npc.alive() {
            self.talk_mut(id).open.clear();
            return true;
        }
        let ends = scene.npc.hostile || scene.angered();
        if ends {
            self.npc_mut(id).hostile = true;
            let talk = self.talk_mut(id);
            talk.hostile = true;
            talk.open.clear();
        }
        ends
    }

    fn follow_topic(&mut self, id: u32, next: &str, item: Option<String>) {
        let open = &mut self.talk_mut(id).open;
        match next {
            DONE => open.clear(),
            BACK => {
                let left = open.pop().and_then(|open| category(&open.topic));
                while left.is_some() && open.last().is_some_and(|o| category(&o.topic) == left) {
                    open.pop();
                }
            }
            _ => self.push_topic(id, next.to_owned(), item),
        }
    }

    fn push_topic(&mut self, id: u32, topic: String, item: Option<String>) {
        let roll = self.talk_rolls().next();
        let open = &mut self.talk_mut(id).open;
        // Asking the same again needs no second way back.
        if open.last().is_some_and(|last| last.topic == topic) {
            open.pop();
        }
        if open.len() == DEEPEST {
            open.remove(1);
        }
        open.push(Open { topic, roll, item });
    }

    /// What the resident does on their own right after the line of a topic.
    fn run_openers(&mut self, id: u32, report: &mut NpcReport) -> Result<bool> {
        let data = self
            .community
            .as_ref()
            .context("community disabled")?
            .data
            .clone();
        let Some(open) = self
            .npc(id)
            .and_then(|n| n.features.talk.as_ref()?.open.last())
        else {
            return Ok(false);
        };
        let (topic, item) = (open.topic.clone(), open.item.clone());
        let sides = [Who::Player, Who::Resident];
        let old = sides.map(|who| self.talk_state(id, who));
        let (mut acted, mut applied) = (false, false);
        for opener in data
            .0
            .topics
            .get(&topic)
            .into_iter()
            .flat_map(|t| &t.openers)
        {
            let runs = self.scene(id).is_some_and(|s| s.opens(opener) == Ok(true));
            // The first topic of a talk cannot be refused, only its deed can.
            // The history has room for one entry at a time. A second one
            // waits until the topic comes up again.
            if !runs
                || self.steps(&opener.act) > 0 && self.just_booked()
                || self
                    .outcome_lock(id, &opener.act, item.as_deref())
                    .is_some()
            {
                continue;
            }
            self.apply_outcome(id, &opener.act, item.as_deref(), report)?;
            if let Some(key) = &opener.once {
                self.talk_variables(id, Who::Player)
                    .insert(key.clone(), "yes".to_owned());
            }
            acted |= opener.act.acts();
            applied = true;
        }
        let new = sides.map(|who| self.talk_state(id, who));
        let [player, resident] = [0, 1].map(|i| Past::between(&old[i], &new[i]));
        self.talk_mut(id).before = Before { player, resident };
        if applied {
            self.turn_hostile(id);
        }
        Ok(acted)
    }

    fn pass_talk(&mut self, id: u32) {
        let now = self.elapsed_moves;
        if let Some(memory) = self.community.as_mut().and_then(|c| c.state.talk.as_mut()) {
            memory
                .effects
                .retain(|_, until| until.map_or(true, |until| until > now));
        }
        let Some(npc) = self.npc(id).filter(|n| n.features.talk.is_some()) else {
            return;
        };
        let near = if npc.distant_chat() {
            self.can_chat_at_distance(id)
        } else {
            npc.alive() && !npc.hostile && npc.zone == self.active_zone() && self.npc_in_reach(npc)
        };
        let talk = self.talk_mut(id);
        talk.effects
            .retain(|_, until| until.map_or(true, |until| until > now));
        if !near {
            talk.open.clear();
        }
        self.trim_talk(id);
    }

    /// Leave nothing in the save when there is nothing to remember.
    fn trim_talk(&mut self, id: u32) {
        let talk = &mut self.npc_mut(id).features.talk;
        if let Some(talk) = talk.as_mut().filter(|talk| talk.open.is_empty()) {
            talk.distant = false;
            talk.quest = None;
            talk.before = Before::default();
        }
        if talk.as_ref().is_some_and(|talk| *talk == Talk::default()) {
            *talk = None;
        }
    }

    /// A mission settled outside the talk leaves its topics behind, and
    /// nobody goes on talking to the dead or to an enemy.
    pub(super) fn drop_mission_talk(&mut self, id: u32) {
        if self.conversing(id) {
            self.talk_mut(id).open.clear();
            self.trim_talk(id);
        }
    }

    /// BN gives an ally another first topic with these orders. Somebody who
    /// is told to wait or to come along without having joined keeps theirs.
    pub(super) fn greet_next(&mut self, id: u32, topic: &str) {
        if self.in_wave(WAVE) {
            self.start_next(id, topic);
        }
    }

    fn talk_mut(&mut self, id: u32) -> &mut Talk {
        self.npc_mut(id)
            .features
            .talk
            .get_or_insert_with(Talk::default)
    }

    fn talk_memory(&self) -> Option<&Memory> {
        self.community.as_ref()?.state.talk.as_ref()
    }

    fn talk_memory_mut(&mut self) -> &mut Memory {
        let c = self.community.as_mut().expect("enabled");
        c.state.talk.get_or_insert_with(Memory::default)
    }

    pub(super) fn talk_rolls(&mut self) -> &mut Random {
        let c = self.community.as_ref().expect("enabled");
        let seed = c.teacher_seed.unwrap_or(self.combat.0) ^ 0x7461_6c6b_5f72_6e67;
        let rng = &mut self.talk_memory_mut().rng;
        rng.get_or_insert(Random(seed))
    }

    fn talk_effects(&mut self, id: u32, who: Who) -> &mut Effects {
        match who {
            Who::Player => &mut self.talk_memory_mut().effects,
            Who::Resident => &mut self.talk_mut(id).effects,
        }
    }

    fn eloquence(&self) -> i32 {
        let intelligence = self.training().map_or(8, |t| t.stats.intelligence);
        i32::from(self.effective_intelligence(intelligence))
            + i32::from(self.perception())
            + 3 * i32::from(self.skill("speech"))
    }

    fn social_bonus(&self, choice: super::Approach) -> i32 {
        let i = usize::from(choice == super::Approach::Intimidate);
        let implants = self.installed_bionics().map(|(b, _)| b);
        let implants = implants
            .filter(|b| b.passive_dialogue())
            .map(|b| b.social[i]);
        let mutations = self.mutations().map(|m| m.social[i]);
        mutations.chain(implants).map(i32::from).sum()
    }

    fn all_skills(&self) -> BTreeMap<String, u8> {
        self.training()
            .map(|t| t.skills.clone())
            .unwrap_or_default()
    }

    /// Carried items by kind, also drinks in their bottles.
    fn carried_goods(&self) -> impl Iterator<Item = (crate::Item, u64)> + '_ {
        let carried = self.instances().filter(|it| it.position.is_none());
        carried.flat_map(|it| {
            let count = self.pack_charges(it.id).unwrap_or(1);
            let inside = self.contents(it.id).map(|c| (c.kind, u64::from(c.charges)));
            std::iter::once((it.kind, u64::from(count))).chain(inside)
        })
    }

    fn carried_count(&self, name: &str) -> u64 {
        let goods = self.carried_goods();
        goods
            .filter(|(kind, _)| self.item_id(*kind) == name)
            .map(|(_, n)| n)
            .sum()
    }

    fn date(&self) -> Option<crate::calendar::ClockReading> {
        let calendar = self.senses.as_ref()?.calendar;
        Some(calendar.at(self.elapsed_moves))
    }

    /// Set the start of the cataclysm of a new game that did not begin it at
    /// midnight of the first day of play, as BN's season scenarios do.
    pub fn set_cataclysm_start(&mut self, second: i64) -> Result<()> {
        ensure!(self.elapsed_moves == 0, "the game has already started");
        self.cataclysm = Some(second);
        Ok(())
    }

    /// Whole days of calendar::turn - calendar::start_of_cataclysm.
    pub fn days_since_cataclysm(&self) -> Option<u64> {
        const DAY: i64 = 24 * 60 * 60;
        let calendar = self.senses.as_ref()?.calendar;
        let at = |moves| {
            let now = calendar.at(moves);
            let clock = i64::from(now.hour) * 3600 + i64::from(now.minute) * 60;
            let day = i64::try_from(now.days).unwrap_or(i64::MAX / DAY);
            day * DAY + clock + i64::from(now.second)
        };
        let start = self
            .cataclysm
            .unwrap_or_else(|| at(0).div_euclid(DAY) * DAY);
        let passed = at(self.elapsed_moves).saturating_sub(start);
        Some(u64::try_from(passed / DAY).unwrap_or(0))
    }
}

/// Remaining restock time in the two largest units that matter, matching the
/// Buy screen readout (`next_delivery`).
fn restock_interval(moves: u64) -> String {
    let minute = u64::from(crate::MOVES_PER_TURN) * 60;
    let hour = 60 * minute;
    let (days, hours) = (moves / (24 * hour), moves / hour % 24);
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        let minutes = moves / minute % 60;
        format!("{hours}h {minutes}m")
    } else {
        let minutes = moves.div_ceil(minute).max(1);
        format!("{minutes}m")
    }
}

#[cfg(test)]
mod tests {
    use super::restock_interval;

    /// Check `restock_interval` matches the Buy screen rounding at day, hour,
    /// minute, and zero boundaries.
    #[test]
    fn restock_interval_matches_buy_screen_units() {
        assert_eq!(restock_interval(25_920_000), "3d 0h");
        assert_eq!(restock_interval(25_919_900), "2d 23h");
        assert_eq!(restock_interval(1_919_900), "5h 19m");
        assert_eq!(restock_interval(4_900), "1m");
        assert_eq!(restock_interval(0), "1m");
    }
}
