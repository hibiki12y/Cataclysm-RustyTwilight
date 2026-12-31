//! Reads the talk topics of BN into typed lines, replies and speaker effects,
//! with the snippets their text uses and the background traits of residents.
//!
//! A record never fails to load. A condition or effect that CRT does not know
//! stays in the topic under its BN name, and the reply that needs it is locked.
use super::super::data::{effects, text};
use super::{
    conditions::{Condition, Who},
    effects::Effect,
};
use crate::{random::Random, MOVES_PER_TURN};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Ends a conversation and steps back to the topic before.
pub(super) const DONE: &str = "TALK_DONE";
pub(super) const BACK: &str = "TALK_NONE";

#[derive(Clone, Debug, Default)]
pub(in crate::world::community) struct Topics {
    topics: BTreeMap<String, Topic>,
    snippets: BTreeMap<String, Vec<String>>,
    pub(super) people: People,
    /// Variables that a mission or one of CRT's own dialogues writes.
    kept: BTreeSet<String>,
    /// Those of them that CRT's own code reads or that a mission counts with.
    /// No topic can write these.
    counted: BTreeSet<String>,
    /// Whether a mission is urgent, and how hard it is.
    missions: BTreeMap<String, (bool, i32)>,
    /// The item that a faction pays with.
    money: BTreeMap<String, String>,
}

impl Topics {
    /// Whether a talk that starts here can open a trade. The topic of a friend
    /// starts another talk, and the reward of a mission is paid with credit.
    pub(super) fn trades(&self, first: &str) -> bool {
        let mut seen = BTreeSet::from([first]);
        let mut open = vec![first];
        while let Some(topic) = open.pop() {
            let Some(topic) = self.topics.get(topic) else {
                continue;
            };
            let repeats = topic.repeats.iter().map(|row| &row.reply);
            let replies = topic.replies.iter().chain(repeats);
            let ends = replies.flat_map(|reply| [&reply.success, &reply.failure]);
            for end in ends.chain(topic.openers.iter().map(|opener| &opener.act)) {
                let has = |test: fn(&Effect) -> bool| end.effects.iter().any(test);
                if has(|e| matches!(e, Effect::Trade)) && !has(|e| matches!(e, Effect::Reward)) {
                    return true;
                }
                if end.next != "TALK_FRIEND" && seen.insert(&end.next) {
                    open.push(&end.next);
                }
            }
        }
        false
    }

    /// The gender of a resident who has a template only in this game.
    pub(in crate::world::community) fn set_man(&mut self, template: &str, man: bool) {
        self.people.men.insert(template.to_owned(), man);
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Topic {
    pub line: Line,
    pub replies: Vec<Reply>,
    pub repeats: Vec<Repeat>,
    pub openers: Vec<Opener>,
    /// The built-in replies of the game are left out.
    pub alone: bool,
}

#[derive(Clone, Debug, Default)]
pub(super) enum Line {
    #[default]
    Nothing,
    Text(String),
    /// One of these at random, chosen when the topic opens.
    Any(Vec<Line>),
    /// All of these, one after the other.
    All(Vec<Line>),
    If {
        when: Condition,
        yes: Box<Line>,
        no: Box<Line>,
    },
}

/// What a resident does after the line, before the player answers.
#[derive(Clone, Debug)]
pub(super) struct Opener {
    pub when: Condition,
    /// A player variable. Its effects run only while it is not set.
    pub once: Option<String>,
    pub act: Outcome,
}

#[derive(Clone, Debug)]
pub(super) struct Reply {
    pub text: Wording,
    pub when: Condition,
    /// Only the first matching switch is offered. A default one does not
    /// count as a match.
    pub switch: Option<Switch>,
    pub trial: Option<Trial>,
    pub success: Outcome,
    pub failure: Outcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Switch {
    Case,
    Default,
}

#[derive(Clone, Debug)]
pub(super) struct Wording {
    pub when: Condition,
    pub yes: String,
    pub no: String,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Opinion {
    pub trust: i32,
    pub fear: i32,
    pub value: i32,
    pub anger: i32,
    /// Trade credit in cents.
    pub owed: i32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Outcome {
    pub next: String,
    pub effects: Vec<Effect>,
    pub opinion: Opinion,
    /// The value of the selected mission buys favor, divided by each of these.
    pub favor: Opinion,
}

#[derive(Clone, Debug)]
pub(super) struct Trial {
    pub kind: TrialKind,
    pub difficulty: i32,
    pub modifiers: Vec<(Factor, i32)>,
}

#[derive(Clone, Debug)]
pub(super) enum TrialKind {
    Lie,
    Persuade,
    Intimidate,
    Condition(Condition),
}

/// What a trial or a debt can depend on. BN ignores names it does not know.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Factor {
    Anger,
    Fear,
    Trust,
    Value,
    PosFear,
    Aggression,
    Altruism,
    Bravery,
    Collector,
    Missions,
    Intimidation,
    Total,
    Nothing,
}

/// The same reply for each carried item of a list or category.
#[derive(Clone, Debug)]
pub(super) struct Repeat {
    /// In the order of the data.
    pub items: Vec<String>,
    pub categories: BTreeSet<String>,
    /// The resident has to carry the item.
    pub theirs: bool,
    pub reply: Reply,
}

/// What the data says about a resident beyond the template.
#[derive(Clone, Debug, Default)]
pub(super) struct People {
    classes: BTreeMap<String, Draws>,
    groups: BTreeMap<String, Draws>,
    men: BTreeMap<String, bool>,
    flags: BTreeMap<String, BTreeSet<String>>,
    timings: BTreeMap<String, Timing>,
}

/// How long an effect lasts by its definition.
#[derive(Clone, Copy, Debug)]
pub(super) struct Timing {
    /// Without an end, whatever time a topic gives.
    permanent: bool,
    /// How much of the time counts in percent when the effect is already there.
    again: i64,
    /// The longest time in seconds.
    longest: Option<i64>,
}

#[derive(Clone, Debug, Default)]
struct Draws {
    /// Pick one entry by weight instead of trying each by its percentage.
    single: bool,
    entries: Vec<Draw>,
}

#[derive(Clone, Debug)]
struct Draw {
    group: bool,
    id: String,
    chance: u32,
}

impl Topics {
    pub(in crate::world::community) fn read(rows: &[Value]) -> Self {
        let mut topics = Self::default();
        for key in super::variables::KEPT {
            let key = format!("npctalk_var_{key}");
            topics.counted.insert(key.clone());
            topics.kept.insert(key);
        }
        for row in rows {
            match text(&row["type"]) {
                "talk_topic" => topics.add(row),
                "mission_definition" => {
                    let urgency = (row["urgent"] == true, number(&row["difficulty"]));
                    topics.missions.insert(text(&row["id"]).to_owned(), urgency);
                    topics.keep(row);
                }
                "faction" => {
                    if let Some(item) = row["currency"].as_str() {
                        let id = text(&row["id"]).to_owned();
                        topics.money.insert(id, item.to_owned());
                    }
                }
                _ => topics.people.read(row),
            }
        }
        topics.read_snippets(rows);
        topics
    }

    /// Records with the same id share one topic, as in json_talk_topic::load.
    fn add(&mut self, row: &Value) {
        let mut ids = effects(&row["id"]).filter_map(Value::as_str);
        let first = ids.next().unwrap_or_default();
        for id in std::iter::once(first).chain(ids) {
            let mut inline = Vec::new();
            let topic = self.topics.entry(id.to_owned()).or_default();
            if let Some(line) = row.get("dynamic_line") {
                topic.line = Line::read(line);
            }
            let mut reply = |row| Reply::read(row, &mut inline);
            topic
                .replies
                .extend(list(&row["responses"]).map(&mut reply));
            let repeats = list(&row["repeat_responses"]);
            topic.repeats.extend(repeats.map(|row| {
                Repeat {
                    items: effects(&row["for_item"])
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                    categories: names(&row["for_category"]),
                    theirs: row["is_npc"] == true,
                    reply: reply(&row["response"]),
                }
            }));
            let openers = list(&row["speaker_effect"]);
            topic.openers.extend(openers.map(|row| {
                Opener {
                    when: Condition::optional(&row["condition"]),
                    once: row["sentinel"]
                        .as_str()
                        .map(|name| format!("npctalk_var_sentinel_{first}_{name}")),
                    act: Outcome::read(row, &mut Vec::new()),
                }
            }));
            topic.alone |= row["replace_built_in_responses"] == true;
            for row in inline {
                self.add(&row);
            }
        }
    }

    fn keep(&mut self, row: &Value) {
        if let Some(key) = Effect::variable(row) {
            if ["u_add_var", "npc_add_var"]
                .iter()
                .all(|k| row[k].is_null())
            {
                self.counted.insert(key.clone());
            }
            self.kept.insert(key);
        }
        match row {
            Value::Object(row) => row.values().for_each(|v| self.keep(v)),
            Value::Array(rows) => rows.iter().for_each(|v| self.keep(v)),
            _ => (),
        }
    }

    /// Keep only the categories that a topic can reach.
    fn read_snippets(&mut self, rows: &[Value]) {
        let mut all: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for row in rows.iter().filter(|row| row["type"] == "snippet") {
            let lines = effects(&row["text"]).map(|v| text(v.get("text").unwrap_or(v)));
            let category = all.entry(text(&row["category"])).or_default();
            category.extend(lines.filter(|line| !line.is_empty()));
        }
        let mut wanted: Vec<String> = Vec::new();
        self.texts(&mut |text| tags(text, &mut wanted));
        while let Some(tag) = wanted.pop() {
            if self.snippets.contains_key(&tag) {
                continue;
            }
            // The only category that BN names without the brackets of a tag.
            let category = if tag == "<hint>" { "hint" } else { &tag };
            if let Some(lines) = all.get(category) {
                lines.iter().for_each(|line| tags(line, &mut wanted));
                let lines = lines.iter().map(|&line| line.to_owned()).collect();
                self.snippets.insert(tag, lines);
            }
        }
    }

    /// The texts of all lines, replies and the snippets for their tags.
    pub(super) fn texts<'a>(&'a self, see: &mut impl FnMut(&'a str)) {
        for topic in self.topics.values() {
            topic.line.visit(see);
            let repeats = topic.repeats.iter().map(|r| &r.reply);
            for reply in topic.replies.iter().chain(repeats) {
                see(&reply.text.yes);
                see(&reply.text.no);
            }
        }
        self.snippets.values().flatten().for_each(|line| see(line));
    }

    pub(super) fn get(&self, id: &str) -> Option<&Topic> {
        self.topics.get(id)
    }

    pub(super) fn snippets(&self, tag: &str) -> Option<&[String]> {
        self.snippets.get(tag).map(Vec::as_slice)
    }

    pub(super) fn urgency(&self, mission: &str) -> (bool, i32) {
        self.missions.get(mission).copied().unwrap_or_default()
    }

    pub(super) fn keeps(&self, key: &str) -> bool {
        self.kept.contains(key)
    }

    /// Whether a mission and a topic can both set this variable. Its last
    /// writer decides its value, as in BN.
    pub(in crate::world::community) fn shares(&self, key: &str) -> bool {
        self.kept.contains(key) && !self.counted.contains(key)
    }

    pub(super) fn money(&self, faction: &str) -> Option<&str> {
        self.money.get(faction).map(String::as_str)
    }

    /// Everything that a reply or a resident can do.
    fn deeds(&self) -> impl Iterator<Item = &Effect> {
        self.topics.values().flat_map(|topic| {
            let repeats = topic.repeats.iter().map(|r| &r.reply);
            let replies = topic.replies.iter().chain(repeats);
            let ends = replies.flat_map(|reply| [&reply.success, &reply.failure]);
            let openers = topic.openers.iter().map(|opener| &opener.act);
            ends.chain(openers).flat_map(|out| &out.effects)
        })
    }

    pub(super) fn writes(&self, who: Who, key: &str) -> bool {
        let mut openers = self.topics.values().flat_map(|topic| &topic.openers);
        self.deeds().any(|deed| deed.writes(who, key)) || openers.any(|o| o.writes(who, key))
    }

    pub(super) fn affects(&self, who: Who, id: &str) -> bool {
        self.deeds().any(|deed| deed.affects(who, id))
    }

    pub(super) fn teaches(&self, id: &str) -> bool {
        self.deeds()
            .any(|deed| matches!(deed, Effect::Learn(name) if name == id))
    }

    /// The names of the conditions and effects that lock a reply.
    pub(in crate::world::community) fn unsupported(&self) -> (BTreeSet<&str>, BTreeSet<&str>) {
        let (mut conditions, mut acts) = (BTreeSet::new(), BTreeSet::new());
        for topic in self.topics.values() {
            topic.line.conditions(&mut conditions);
            for opener in &topic.openers {
                opener.when.unsupported(&mut conditions);
                acts.extend(opener.act.unsupported());
            }
            let repeats = topic.repeats.iter().map(|r| &r.reply);
            for reply in topic.replies.iter().chain(repeats) {
                reply.when.unsupported(&mut conditions);
                reply.text.when.unsupported(&mut conditions);
                if let Some(TrialKind::Condition(when)) = reply.trial.as_ref().map(|t| &t.kind) {
                    when.unsupported(&mut conditions);
                }
                acts.extend(reply.success.unsupported());
                acts.extend(reply.failure.unsupported());
            }
        }
        (conditions, acts)
    }

    pub(in crate::world::community) fn len(&self) -> usize {
        self.topics.len()
    }
}

impl Opener {
    pub fn writes(&self, who: Who, key: &str) -> bool {
        who == Who::Player && self.once.as_deref() == Some(key)
            || self.act.effects.iter().any(|deed| deed.writes(who, key))
    }

    pub fn affects(&self, who: Who, id: &str) -> bool {
        self.act.effects.iter().any(|deed| deed.affects(who, id))
    }
}

/// BN writes a single record without the brackets of a list.
fn list(value: &Value) -> impl Iterator<Item = &Value> {
    effects(value).filter(|v| !v.is_null())
}

fn names(value: &Value) -> BTreeSet<String> {
    effects(value)
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

pub(super) fn number(value: &Value) -> i32 {
    let n = value.as_i64().unwrap_or_default();
    n.clamp(i32::MIN.into(), i32::MAX.into()) as i32
}

fn tags(line: &str, out: &mut Vec<String>) {
    for part in line.split_inclusive('>').filter(|p| p.ends_with('>')) {
        if let Some(start) = part.rfind('<') {
            out.push(part[start..].to_owned());
        }
    }
}

impl Line {
    fn read(value: &Value) -> Self {
        if let Some(lines) = value.as_array() {
            return Self::Any(lines.iter().map(Self::read).collect());
        }
        let Some(row) = value.as_object() else {
            return Self::Text(text(value).to_owned());
        };
        if row.contains_key("str") || row.contains_key("str_sp") {
            return Self::Text(text(value).to_owned());
        }
        let branches = row.contains_key("yes") || row.contains_key("no");
        if let Some(lines) = row.get("and").filter(|_| !branches) {
            return Self::All(effects(lines).map(Self::read).collect());
        }
        if let Some(line) = row.get("gendered_line") {
            return Self::read(line);
        }
        if row.contains_key("give_hint") {
            return Self::Text("<hint>".to_owned());
        }
        // The reason of a refusal. No order of CRT leaves one behind.
        if row.contains_key("use_reason") {
            return Self::Nothing;
        }
        let branch = |key: &str| Box::new(row.get(key).map_or(Self::Nothing, Self::read));
        // A plain condition can hold the line itself instead of "yes".
        let plain = row
            .iter()
            .find(|(key, line)| {
                !matches!(key.as_str(), "yes" | "no")
                    && !line.is_boolean()
                    && Condition::simple(key).is_some()
            })
            .and_then(|(key, line)| Some((Condition::simple(key)?, line)));
        match plain {
            Some((when, line)) => Self::If {
                when,
                yes: Box::new(Self::read(line)),
                no: branch("no"),
            },
            None => Self::If {
                when: Condition::read(value),
                yes: branch("yes"),
                no: branch("no"),
            },
        }
    }

    fn visit<'a>(&'a self, see: &mut impl FnMut(&'a str)) {
        match self {
            Self::Nothing => (),
            Self::Text(line) => see(line),
            Self::Any(lines) | Self::All(lines) => {
                for line in lines {
                    line.visit(see);
                }
            }
            Self::If { yes, no, .. } => {
                yes.visit(see);
                no.visit(see);
            }
        }
    }

    fn conditions<'a>(&'a self, out: &mut BTreeSet<&'a str>) {
        match self {
            Self::Nothing | Self::Text(_) => (),
            Self::Any(lines) | Self::All(lines) => {
                lines.iter().for_each(|line| line.conditions(out));
            }
            Self::If { when, yes, no } => {
                when.unsupported(out);
                yes.conditions(out);
                no.conditions(out);
            }
        }
    }
}

impl Reply {
    fn read(row: &Value, inline: &mut Vec<Value>) -> Self {
        let trial = Trial::read(&row["trial"]);
        let direct = row.get("topic").is_some();
        let success = if direct { row } else { &row["success"] };
        Self {
            text: Wording::read(row),
            when: Condition::optional(&row["condition"]),
            switch: (row["switch"] == true).then(|| {
                if row["default"] == true {
                    Switch::Default
                } else {
                    Switch::Case
                }
            }),
            success: Outcome::read(success, inline),
            failure: trial
                .as_ref()
                .map(|_| Outcome::read(&row["failure"], inline))
                .unwrap_or_default(),
            trial,
        }
    }
}

impl Wording {
    fn read(row: &Value) -> Self {
        let both = &row["truefalsetext"];
        if both.is_object() {
            return Self {
                when: Condition::read(&both["condition"]),
                yes: text(&both["true"]).to_owned(),
                no: text(&both["false"]).to_owned(),
            };
        }
        let line = text(&row["text"]).to_owned();
        Self {
            when: Condition::Always,
            yes: line,
            no: String::new(),
        }
    }
}

impl Opinion {
    fn read(row: &Value) -> Self {
        Self {
            trust: number(&row["trust"]),
            fear: number(&row["fear"]),
            value: number(&row["value"]),
            anger: number(&row["anger"]),
            owed: number(&row["owed"]),
        }
    }
}

impl Outcome {
    fn read(row: &Value, inline: &mut Vec<Value>) -> Self {
        let topic = &row["topic"];
        if topic.is_object() {
            inline.push(topic.clone());
        }
        let next = topic.as_str().or_else(|| topic["id"].as_str());
        Self {
            next: next.unwrap_or(DONE).to_owned(),
            effects: list(&row["effect"]).flat_map(Effect::read).collect(),
            opinion: Opinion::read(&row["opinion"]),
            favor: Opinion::read(&row["mission_opinion"]),
        }
    }

    pub fn unsupported(&self) -> impl Iterator<Item = &str> {
        self.effects.iter().filter_map(|effect| match effect {
            Effect::Unsupported(name) => Some(name.as_str()),
            _ => None,
        })
    }

    /// Whether choosing this changes more than the topic.
    pub fn acts(&self) -> bool {
        !self.effects.is_empty()
            || self.opinion != Opinion::default()
            || self.favor != Opinion::default()
    }
}

impl Trial {
    fn read(row: &Value) -> Option<Self> {
        let kind = match row["type"].as_str()? {
            "LIE" => TrialKind::Lie,
            "PERSUADE" => TrialKind::Persuade,
            "INTIMIDATE" => TrialKind::Intimidate,
            "CONDITION" => TrialKind::Condition(Condition::read(&row["condition"])),
            _ => return None,
        };
        Some(Self {
            kind,
            difficulty: number(&row["difficulty"]),
            modifiers: Factor::list(&row["mod"]),
        })
    }
}

impl Factor {
    pub fn list(rows: &Value) -> Vec<(Self, i32)> {
        list(rows)
            .map(|row| (Self::read(text(&row[0])), number(&row[1])))
            .collect()
    }

    fn read(name: &str) -> Self {
        match name {
            "ANGER" => Self::Anger,
            "FEAR" => Self::Fear,
            "TRUST" => Self::Trust,
            "VALUE" => Self::Value,
            "POS_FEAR" => Self::PosFear,
            "AGGRESSION" => Self::Aggression,
            "ALTRUISM" => Self::Altruism,
            "BRAVERY" => Self::Bravery,
            "COLLECTOR" => Self::Collector,
            "MISSIONS" => Self::Missions,
            // parse_mod of BN asks the player for both.
            "U_INTIMIDATE" | "NPC_INTIMIDATE" => Self::Intimidation,
            "TOTAL" => Self::Total,
            _ => Self::Nothing,
        }
    }
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            permanent: false,
            again: 100,
            longest: None,
        }
    }
}

/// The members of an effect that [`Timing`] reads.
pub(in crate::world::community) fn times_effect(key: &str) -> bool {
    matches!(
        key,
        "type" | "id" | "permanent" | "dur_add_perc" | "max_duration"
    )
}

impl Timing {
    fn read(row: &Value) -> Self {
        let longest = &row["max_duration"];
        let longest = longest
            .as_i64()
            .or_else(|| crate::catalog::duration(longest));
        Self {
            permanent: row["permanent"] == true,
            again: row.get("dur_add_perc").map_or(100, number).into(),
            longest: longest.filter(|&n| n > 0),
        }
    }

    /// When an effect ends that starts now or that is already there until
    /// `old`. More time adds to what is left, as in Creature::add_effect.
    pub fn extend(self, old: Option<Option<u64>>, seconds: Option<u32>, now: u64) -> Option<u64> {
        let seconds = i64::from(seconds.filter(|_| !self.permanent)?);
        let turn = i64::from(MOVES_PER_TURN);
        let left = match old {
            Some(until) => until?.saturating_sub(now),
            None => 0,
        };
        let more = if left > 0 {
            seconds.saturating_mul(self.again) / 100
        } else {
            seconds
        };
        let left = i64::try_from(left).unwrap_or(i64::MAX);
        let time = left.saturating_add(more.saturating_mul(turn));
        let most = self.longest.map_or(i64::MAX, |n| n.saturating_mul(turn));
        Some(now.saturating_add(time.clamp(0, most).unsigned_abs()))
    }
}

impl People {
    fn read(&mut self, row: &Value) {
        let id = text(&row["id"]).to_owned();
        match text(&row["type"]) {
            "npc" => {
                if let Some(gender) = row["gender"].as_str() {
                    self.men.insert(id, gender == "male");
                }
            }
            "npc_class" => {
                let mut draws = Draws::default();
                draws.read(&row["traits"]);
                self.classes.insert(id, draws);
            }
            "trait_group" => {
                let group = self.groups.entry(id).or_default();
                group.single = row["subtype"] != "collection";
                group.read(&row["traits"]);
            }
            "mutation" if !row["flags"].is_null() => {
                self.flags.insert(id, names(&row["flags"]));
            }
            "effect_type" => {
                self.timings.insert(id, Timing::read(row));
            }
            _ => (),
        }
    }

    pub fn timing(&self, effect: &str) -> Timing {
        self.timings.get(effect).copied().unwrap_or_default()
    }

    pub fn flagged(&self, id: &str, flag: &str) -> bool {
        self.flags.get(id).is_some_and(|flags| flags.contains(flag))
    }

    /// Half of those whose template does not say it are men.
    pub fn man(&self, template: &str, rolls: &mut Random) -> bool {
        let other = rolls.below(2) == 0;
        self.men.get(template).copied().unwrap_or(other)
    }

    pub fn traits(&self, class: &str, rolls: &mut Random) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        if let Some(draws) = self.classes.get(class) {
            self.draw(draws, rolls, &mut out, 0);
        }
        out
    }

    fn draw(&self, draws: &Draws, rolls: &mut Random, out: &mut BTreeSet<String>, depth: u8) {
        let mut give = |draw: &Draw, rolls: &mut Random| {
            if !draw.group {
                out.insert(draw.id.clone());
            } else if let Some(group) = self.groups.get(&draw.id).filter(|_| depth < 16) {
                self.draw(group, rolls, out, depth + 1);
            }
        };
        if !draws.single {
            for draw in &draws.entries {
                if rolls.below(100) < u64::from(draw.chance) {
                    give(draw, rolls);
                }
            }
            return;
        }
        let total: u64 = draws.entries.iter().map(|d| u64::from(d.chance)).sum();
        if total == 0 {
            return;
        }
        let mut left = rolls.below(total);
        for draw in &draws.entries {
            if let Some(rest) = left.checked_sub(u64::from(draw.chance)) {
                left = rest;
            } else {
                return give(draw, rolls);
            }
        }
    }
}

impl Draws {
    fn read(&mut self, rows: &Value) {
        self.entries.extend(list(rows).filter_map(|row| {
            let chance = row
                .get("prob")
                .or_else(|| row.get(1))
                .and_then(Value::as_u64);
            let group = row["group"].as_str();
            let id = group
                .or_else(|| row["trait"].as_str())
                .or_else(|| row[0].as_str())
                .or_else(|| row.as_str())?;
            Some(Draw {
                group: group.is_some(),
                id: id.to_owned(),
                chance: chance.map_or(100, |n| n.min(1_000_000) as u32),
            })
        }));
    }
}
