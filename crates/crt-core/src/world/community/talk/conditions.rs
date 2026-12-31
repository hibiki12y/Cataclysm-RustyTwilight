//! Conditions of talk topics. Each asks the state that CRT already keeps, so
//! a resident answers to the same skills, items and missions as the game.
use super::super::QuestStatus;
use super::{topics::number, Scene};
use crate::calendar::Season;
use serde_json::Value;
use std::{collections::BTreeSet, ops::RangeInclusive};

/// Whose state a condition or effect of a topic means.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Who {
    Player,
    Resident,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Stat {
    Strength,
    Dexterity,
    Intelligence,
    Perception,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Need {
    Hunger,
    Thirst,
    Fatigue,
}

#[derive(Clone, Debug)]
pub(super) enum Condition {
    Always,
    /// The survivor carries what was taken from the faction of the resident.
    StolenItem,
    /// Also what BN tests without ever setting it, and what no resident of
    /// CRT does: ride, drive, speak by radio or work at an activity.
    Never,
    Not(Box<Condition>),
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Variable {
        who: Who,
        key: String,
        value: String,
    },
    Compare {
        who: Who,
        key: String,
        op: String,
        value: i32,
    },
    Trait {
        who: Who,
        any: Vec<String>,
    },
    TraitFlag {
        who: Who,
        flag: String,
    },
    Effect {
        who: Who,
        id: String,
    },
    Stat(Stat, i32),
    Skill(String, i32),
    Wearing(String),
    Item(String, i32),
    Armed(Who),
    /// How many missions the resident has to offer or gave to the player.
    Jobs(QuestStatus, RangeInclusive<usize>),
    /// Whether the selected mission can be reported now.
    Ready(bool),
    Payable,
    Goal(String),
    Mission(String),
    Need(Need, i32),
    Allies(usize),
    Days(u64),
    Season(String),
    Day,
    Driving,
    Man(Who, bool),
    Friend,
    Following,
    Working,
    Serves,
    TeachesSkills,
    TeachesStyles,
    Unsupported(String),
}

/// `Err` holds the BN name of what CRT cannot tell.
pub(super) type Truth<'a> = Result<bool, &'a str>;

impl Condition {
    pub fn optional(value: &Value) -> Self {
        if value.is_null() {
            Self::Always
        } else {
            Self::read(value)
        }
    }

    pub fn read(value: &Value) -> Self {
        if let Some(name) = value.as_str() {
            return Self::simple(name).unwrap_or_else(|| Self::Unsupported(name.to_owned()));
        }
        let all = |rows: &Value| rows.as_array().map(|v| v.iter().map(Self::read).collect());
        if let Some(rows) = all(&value["and"]) {
            return Self::All(rows);
        }
        if let Some(rows) = all(&value["or"]) {
            return Self::Any(rows);
        }
        if let Some(other) = value.get("not") {
            return Self::Not(Box::new(Self::read(other)));
        }
        let keys = value.as_object().into_iter().flat_map(|row| row.keys());
        let mut name = "";
        for key in keys.filter(|key| !matches!(key.as_str(), "yes" | "no")) {
            // A line can also write a plain condition as a key.
            if value[key] == true {
                return Self::read(&Value::from(key.as_str()));
            }
            if let Some(found) = Self::keyed(key, value) {
                return found;
            }
            if name.is_empty() || !matches!(key.as_str(), "type" | "context" | "value" | "op") {
                name = key;
            }
        }
        Self::Unsupported(name.to_owned())
    }

    /// The conditions that BN writes as a plain word.
    pub fn simple(name: &str) -> Option<Self> {
        use QuestStatus::{Active, Offered};
        Some(match name {
            "has_no_available_mission" => Self::Jobs(Offered, 0..=0),
            "has_available_mission" => Self::Jobs(Offered, 1..=1),
            "has_many_available_missions" => Self::Jobs(Offered, 2..=usize::MAX),
            "has_no_assigned_mission" => Self::Jobs(Active, 0..=0),
            "has_assigned_mission" => Self::Jobs(Active, 1..=1),
            "has_many_assigned_missions" => Self::Jobs(Active, 2..=usize::MAX),
            "mission_complete" => Self::Ready(true),
            "mission_incomplete" => Self::Ready(false),
            "mission_has_generic_rewards" => Self::Payable,
            "npc_available" | "npc_service" => Self::Serves,
            "npc_friend" => Self::Friend,
            "npc_following" => Self::Following,
            "npc_has_activity" => Self::Working,
            "npc_male" => Self::Man(Who::Resident, true),
            "npc_female" => Self::Man(Who::Resident, false),
            "u_male" => Self::Man(Who::Player, true),
            "u_female" => Self::Man(Who::Player, false),
            "npc_train_skills" => Self::TeachesSkills,
            "npc_train_styles" => Self::TeachesStyles,
            "npc_is_sleepy" => Self::Need(Need::Fatigue, 190),
            "is_day" => Self::Day,
            "u_driving" => Self::Driving,
            "u_has_weapon" | "u_can_stow_weapon" => Self::Armed(Who::Player),
            "npc_has_weapon" => Self::Armed(Who::Resident),
            "u_has_stolen_item" => Self::StolenItem,
            "mission_failed"
            | "npc_has_destination"
            | "asked_for_item"
            | "has_reason"
            | "has_pickup_list"
            | "npc_is_riding"
            | "npc_driving"
            | "is_by_radio" => Self::Never,
            _ => return None,
        })
    }

    fn keyed(key: &str, row: &Value) -> Option<Self> {
        let value = &row[key];
        let word = || value.as_str().map(str::to_owned);
        let (who, test) = key
            .strip_prefix("u_")
            .map(|test| (Who::Player, test))
            .or_else(|| key.strip_prefix("npc_").map(|test| (Who::Resident, test)))
            .unwrap_or((Who::Player, ""));
        let one = |id: String| Self::Trait { who, any: vec![id] };
        let stat = |stat| Self::Stat(stat, number(value));
        Some(match (who, test) {
            (_, "has_var") => Self::Variable {
                who,
                key: variable(row, key)?,
                value: row["value"].as_str()?.to_owned(),
            },
            (_, "compare_var") => Self::Compare {
                who,
                key: variable(row, key)?,
                op: row["op"].as_str()?.to_owned(),
                value: number(&row["value"]),
            },
            (_, "has_trait") => one(word()?),
            (_, "has_any_trait") => Self::Trait {
                who,
                any: serde_json::from_value(value.clone()).ok()?,
            },
            (_, "has_trait_flag") => Self::TraitFlag { who, flag: word()? },
            (_, "has_effect") => Self::Effect { who, id: word()? },
            (Who::Player, "has_strength") => stat(Stat::Strength),
            (Who::Player, "has_dexterity") => stat(Stat::Dexterity),
            (Who::Player, "has_intelligence") => stat(Stat::Intelligence),
            (Who::Player, "has_perception") => stat(Stat::Perception),
            (Who::Player, "has_skill") => {
                Self::Skill(value["skill"].as_str()?.to_owned(), number(&value["level"]))
            }
            (Who::Player, "is_wearing") => Self::Wearing(word()?),
            (Who::Player, "has_item") => Self::Item(word()?, 1),
            (Who::Player, "has_items") => {
                Self::Item(value["item"].as_str()?.to_owned(), number(&value["count"]))
            }
            (Who::Player, "has_mission") => Self::Mission(word()?),
            // No resident of CRT has an implant.
            (Who::Resident, "has_bionics") => Self::Never,
            (Who::Resident, "allies") => Self::Allies(value.as_u64()? as usize),
            (Who::Resident, "service") if value == true => Self::Serves,
            (Who::Resident, "need") => {
                let need = match value.as_str()? {
                    "hunger" => Need::Hunger,
                    "thirst" => Need::Thirst,
                    "fatigue" => Need::Fatigue,
                    _ => return None,
                };
                let amount = match row["level"].as_str() {
                    Some("TIRED") => 191,
                    Some("DEAD_TIRED") => 383,
                    Some("EXHAUSTED") => 575,
                    Some("MASSIVE_FATIGUE") => 1000,
                    Some(_) => return None,
                    None => number(&row["amount"]),
                };
                Self::Need(need, amount)
            }
            _ => match key {
                "days_since_cataclysm" => Self::Days(value.as_u64()?),
                "is_season" => Self::Season(word()?),
                "mission_goal" => Self::Goal(word()?),
                _ => return None,
            },
        })
    }

    /// Collect the BN names of what cannot be tested.
    pub fn unsupported<'a>(&'a self, out: &mut BTreeSet<&'a str>) {
        match self {
            Self::Unsupported(name) => {
                out.insert(name);
            }
            Self::Not(other) => other.unsupported(out),
            Self::All(rows) | Self::Any(rows) => {
                rows.iter().for_each(|row| row.unsupported(out));
            }
            _ => (),
        }
    }
}

/// The key of a variable in a save of BN: its type and context, if it has
/// any, come before the name.
pub(super) fn variable(row: &Value, key: &str) -> Option<String> {
    let mut name = "npctalk_var".to_owned();
    for part in [&row["type"], &row["context"], &row[key]] {
        if let Some(part) = part.as_str() {
            name.push('_');
            name.push_str(part);
        }
    }
    row[key].is_string().then_some(name)
}

fn compare(left: i32, op: &str, right: i32) -> bool {
    match op {
        "==" => left == right,
        "!=" => left != right,
        "<=" => left <= right,
        ">=" => left >= right,
        "<" => left < right,
        ">" => left > right,
        _ => false,
    }
}

impl Scene<'_, '_> {
    /// An unknown part decides nothing: "and" is still false with a false
    /// part, and "or" is still true with a true one.
    pub fn holds<'a>(&self, when: &'a Condition) -> Truth<'a> {
        let join = |rows: &'a [Condition], stop: bool| {
            let mut unknown = None;
            for row in rows {
                match self.holds(row) {
                    Ok(value) if value == stop => return Ok(stop),
                    Ok(_) => (),
                    Err(name) => {
                        unknown.get_or_insert(name);
                    }
                }
            }
            unknown.map_or(Ok(!stop), Err)
        };
        Ok(match when {
            Condition::Always => true,
            Condition::Never => false,
            Condition::Not(other) => !self.holds(other)?,
            Condition::All(rows) => return join(rows, false),
            Condition::Any(rows) => return join(rows, true),
            Condition::Unsupported(name) => return Err(name),
            other => self.simple(other),
        })
    }

    /// Text and trials take what cannot be told for "no".
    pub fn surely(&self, when: &Condition) -> bool {
        self.holds(when).unwrap_or(false)
    }

    fn simple(&self, when: &Condition) -> bool {
        let w = self.world;
        match when {
            Condition::StolenItem => w
                .npc(self.npc.id)
                .is_some_and(|npc| w.has_stolen_item(&npc.faction)),
            Condition::Variable { who, key, value } => {
                self.variable(*who, key).is_some_and(|v| v == value)
            }
            Condition::Compare {
                who,
                key,
                op,
                value,
            } => {
                let now = self.variable(*who, key).and_then(|v| v.parse().ok());
                compare(now.unwrap_or(0), op, *value)
            }
            Condition::Trait { who, any } => any.iter().any(|id| self.has_trait(*who, id)),
            Condition::TraitFlag { who, flag } => self.has_trait_flag(*who, flag),
            Condition::Effect { who, id } => self.has_effect(*who, id),
            Condition::Stat(stat, least) => i32::from(self.stat(*stat)) >= *least,
            Condition::Skill(id, least) => i32::from(w.skill(id)) >= *least,
            Condition::Wearing(id) => w
                .worn_armor_ids()
                .filter_map(|id| w.instance(id))
                .any(|item| w.item_id(item.kind) == id),
            Condition::Item(id, least) => {
                w.carried_count(id) >= u64::from(least.max(&1).unsigned_abs())
            }
            Condition::Armed(Who::Player) => w.weapon().is_some(),
            Condition::Armed(Who::Resident) => {
                self.npc.gear.as_ref().is_some_and(|g| g.weapon.is_some())
            }
            Condition::Jobs(status, count) => count.contains(&self.jobs(*status).count()),
            Condition::Ready(ready) => self.quest().is_some() && self.ready() == *ready,
            Condition::Payable => self
                .quest()
                .and_then(|(_, q)| w.mission_definition(&q.id))
                .map_or(true, |def| def.generic_rewards),
            Condition::Goal(goal) => self
                .quest()
                .and_then(|(_, q)| w.mission_definition(&q.id))
                .is_some_and(|def| def.native_goal == *goal),
            Condition::Mission(id) => w
                .npcs()
                .flat_map(super::super::Npc::quests)
                .any(|q| q.id == *id && q.status == QuestStatus::Active),
            Condition::Need(need, amount) => {
                let needs = &self.npc.needs;
                let now = match need {
                    Need::Thirst => needs.thirst,
                    Need::Fatigue => needs.fatigue,
                    Need::Hunger => (needs.healthy_kcal - needs.stored_kcal) / 10,
                };
                now > *amount
            }
            Condition::Allies(least) => w.npcs().filter(|n| w.is_ally(n)).count() >= *least,
            Condition::Days(least) => w.days_since_cataclysm().is_some_and(|days| days >= *least),
            Condition::Season(season) => w.date().is_some_and(|now| {
                let name = match now.season {
                    Season::Spring => "spring",
                    Season::Summer => "summer",
                    Season::Autumn => "autumn",
                    Season::Winter => "winter",
                };
                name == season
            }),
            Condition::Day => w.date().map_or(true, |now| !now.is_night),
            Condition::Driving => w.boarded_vehicle().is_some_and(|v| v.speed != 0),
            Condition::Man(Who::Resident, man) => self.man() == *man,
            Condition::Man(Who::Player, man) => w.training().map_or(true, |t| !t.female) == *man,
            Condition::Friend => w.is_friend(self.npc),
            Condition::Following => self.npc.duty == super::super::Duty::Follow,
            Condition::Working => {
                w.in_wave(crate::world::gates::NPC_TALK_LABOR)
                    && w.resident_labor(self.npc.id).is_some()
            }
            Condition::Serves => !self.has_effect(Who::Resident, "currently_busy"),
            Condition::TeachesSkills => w
                .teachable_skills(self.npc.id)
                .is_some_and(|v| !v.is_empty()),
            Condition::TeachesStyles => w
                .teachable_styles(self.npc.id)
                .is_some_and(|v| !v.is_empty()),
            Condition::Always
            | Condition::Never
            | Condition::Not(_)
            | Condition::All(_)
            | Condition::Any(_)
            | Condition::Unsupported(_) => unreachable!("not a single test"),
        }
    }

    fn has_trait(&self, who: Who, id: &str) -> bool {
        match who {
            Who::Player => {
                let w = self.world;
                w.has_mutation(id) || w.training().is_some_and(|t| t.has_trait(id))
            }
            Who::Resident => {
                self.traits().contains(id)
                    || self.talk().is_some_and(|t| t.traits.contains(id))
                    || self.rewards().is_some_and(|r| r.traits.contains(id))
            }
        }
    }

    fn has_trait_flag(&self, who: Who, flag: &str) -> bool {
        let people = &self.topics.people;
        match who {
            Who::Player => self.world.mutations().any(|m| {
                people.flagged(&m.id, flag) || flag == "MUTATION_THRESHOLD" && m.threshold
            }),
            Who::Resident => {
                let learned = self.talk().into_iter().flat_map(|t| &t.traits);
                self.traits()
                    .iter()
                    .chain(learned)
                    .any(|id| people.flagged(id, flag))
            }
        }
    }

    pub(super) fn has_effect(&self, who: Who, id: &str) -> bool {
        let w = self.world;
        if let Some(marked) = w.paper_mark(id).filter(|_| who == Who::Player) {
            return marked;
        }
        let now = w.elapsed_moves;
        let own = match who {
            Who::Player => w.talk_memory().map(|m| &m.effects),
            Who::Resident => self.talk().map(|t| &t.effects),
        };
        let active = || {
            own.and_then(|effects| effects.get(id))
                .is_some_and(|until| until.map_or(true, |until| until > now))
        };
        let past = self.past(who).and_then(|past| past.effects.get(id));
        let active = past.copied().unwrap_or_else(active);
        active || self.has_outer_effect(who, id)
    }

    /// Whether another part of the game keeps this effect. A conversation
    /// cannot end it there.
    pub(super) fn has_outer_effect(&self, who: Who, id: &str) -> bool {
        let w = self.world;
        match who {
            Who::Player => w.native_modifier_active(id) || w.has_spell_effect(id),
            Who::Resident if id == super::REFUSED_LESSON => w
                .training_accounts()
                .and_then(|accounts| accounts.get(&self.npc.id))
                .is_some_and(|account| account.blocked_until > w.elapsed_moves),
            Who::Resident => {
                matches!(id, "infection" | "infected")
                    && self.rewards().is_some_and(|r| r.infection)
            }
        }
    }

    fn stat(&self, stat: Stat) -> u8 {
        let w = self.world;
        let intelligence = || w.training().map_or(8, |t| t.stats.intelligence);
        match stat {
            Stat::Strength => w.spell_survivor().map_or(8, |s| s.strength),
            Stat::Dexterity => w.spell_survivor().map_or(8, |s| s.dexterity),
            Stat::Intelligence => w.effective_intelligence(intelligence()),
            Stat::Perception => w.perception(),
        }
    }
}
