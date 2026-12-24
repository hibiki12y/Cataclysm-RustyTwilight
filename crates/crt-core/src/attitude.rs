//! Initial reactions to an unmodified survivor, from monster::attitude and
//! monfaction::attitude. A monster's faction and its current mood are distinct.

mod relations;
pub(crate) use relations::Relations;

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

use crate::MonsterDefinition;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactionRelation {
    #[default]
    ByMood,
    Neutral,
    Friendly,
    Hate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MonsterAttitude {
    Attack,
    Follow,
    Flee,
    Ignore,
    Friend,
}

#[derive(Default, Debug)]
struct Faction {
    parent: String,
    relations: BTreeMap<String, FactionRelation>,
}

#[derive(Default, Debug)]
pub(crate) struct Factions(BTreeMap<String, Faction>);

impl Factions {
    pub(crate) fn add(&mut self, text: &str) -> Result<()> {
        #[derive(Deserialize)]
        struct Record {
            name: String,
            #[serde(default)]
            base_faction: String,
            #[serde(default, deserialize_with = "crate::catalog::string_set")]
            by_mood: BTreeSet<String>,
            #[serde(default, deserialize_with = "crate::catalog::string_set")]
            neutral: BTreeSet<String>,
            #[serde(default, deserialize_with = "crate::catalog::string_set")]
            friendly: BTreeSet<String>,
            #[serde(default, deserialize_with = "crate::catalog::string_set")]
            hate: BTreeSet<String>,
        }
        let record: Record = serde_json::from_str(text)?;
        let faction = self.0.entry(record.name).or_default();
        faction.parent = record.base_faction;
        for (targets, relation) in [
            (record.by_mood, FactionRelation::ByMood),
            (record.neutral, FactionRelation::Neutral),
            (record.friendly, FactionRelation::Friendly),
            (record.hate, FactionRelation::Hate),
        ] {
            for target in targets {
                faction.relations.insert(target, relation);
            }
        }
        Ok(())
    }

    fn ancestors<'a>(&'a self, mut name: &'a str) -> Result<Vec<&'a str>> {
        let mut path = Vec::new();
        loop {
            ensure!(
                !path.contains(&name),
                "cyclic MONSTER_FACTION base_faction at {name}"
            );
            path.push(name);
            let parent = self.0.get(name).map_or("", |f| f.parent.as_str());
            if name == parent {
                return Ok(path);
            }
            name = parent;
        }
    }

    pub(crate) fn to_player(&self, name: &str) -> Result<FactionRelation> {
        self.relation(name, "player")
    }

    /// BN first inherits source entries, then tries the target's parent.
    /// A parent's explicit "player" entry beats a child's general "human" rule.
    fn relation(&self, source: &str, target: &str) -> Result<FactionRelation> {
        let sources = self.ancestors(source)?;
        for target in self.ancestors(target)? {
            for &source in &sources {
                if let Some(relation) = self.0.get(source).and_then(|f| f.relations.get(target)) {
                    return Ok(*relation);
                }
                if source == target && !source.is_empty() {
                    return Ok(FactionRelation::Friendly);
                }
            }
        }
        // Small stand-alone fixtures can omit the root's by_mood relation.
        Ok(FactionRelation::ByMood)
    }
}

/// What one wild monster does about another one, from monster::attitude_to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Stance {
    Hostile,
    Neutral,
    Friendly,
}

/// Hate attacks in every mood. The morale and the anger of the actor decide
/// the rest.
pub(crate) fn stance(relation: FactionRelation, morale: i32, anger: i32) -> Stance {
    match relation {
        FactionRelation::Friendly => Stance::Friendly,
        FactionRelation::Hate => Stance::Hostile,
        FactionRelation::Neutral => Stance::Neutral,
        FactionRelation::ByMood if morale < 0 || anger < 10 => Stance::Neutral,
        FactionRelation::ByMood => Stance::Hostile,
    }
}

/// monster::attitude gives MATT_FLEE for a low morale, or for no anger at all
/// in a creature that already lost two fifths of its health.
pub(crate) fn flees(morale: i32, anger: i32, hp: u16, max_hp: u16) -> bool {
    if morale < 0 {
        morale.saturating_add(anger) <= 0 || hp <= max_hp / 3
    } else {
        anger <= 0 && u32::from(hp) * 5 <= u32::from(max_hp) * 3
    }
}

/// Dynamic temperament saved on an individual creature, independent of
/// whether its faction normally attacks the player.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mood {
    pub anger: Option<i32>,
    pub morale: Option<i32>,
    pub aggro_character: Option<bool>,
    pub player_anger: i32,
    pub friendly: bool,
}

impl MonsterDefinition {
    /// A newly spawned monster is at full health and has no remembered anger.
    pub fn attitude(&self) -> MonsterAttitude {
        self.reaction(self.hp, 0)
    }

    pub(crate) fn reaction(&self, hp: u16, distance: u16) -> MonsterAttitude {
        self.reaction_with_mood(hp, distance, Mood::default())
    }
    pub(crate) fn reaction_with_mood(&self, hp: u16, distance: u16, mood: Mood) -> MonsterAttitude {
        if mood.friendly {
            return MonsterAttitude::Friend;
        }
        self.reaction_to(self.player_relation, mood.player_anger, hp, distance, mood)
    }

    /// Reaction without the friend conditions. `remembered` is the anger
    /// against the other person's monster faction.
    pub(crate) fn reaction_to(
        &self,
        relation: FactionRelation,
        remembered: i32,
        hp: u16,
        distance: u16,
        mood: Mood,
    ) -> MonsterAttitude {
        use MonsterAttitude::*;
        let base = mood.anger.unwrap_or(self.aggression);
        let morale = mood.morale.unwrap_or(self.morale);
        let memory = self.flags.contains("FACTION_MEMORY");
        let anger = if !memory {
            base
        } else if relation == FactionRelation::ByMood {
            base.max(remembered)
        } else {
            remembered
        };
        match relation {
            FactionRelation::Hate => return Attack,
            FactionRelation::Friendly if anger < 10 => return Friend,
            FactionRelation::Neutral if anger < 10 => return Ignore,
            _ => {}
        }
        if morale < 0 {
            return if morale.saturating_add(anger) > 0 && hp > self.hp / 3 {
                Follow
            } else {
                Flee
            };
        }
        if anger <= 0 {
            return if u32::from(hp) * 5 <= u32::from(self.hp) * 3 {
                Flee
            } else {
                Ignore
            };
        }
        if anger < 10 {
            return Follow;
        }
        if !mood.aggro_character.unwrap_or(self.aggro_character) && !memory {
            return Ignore;
        }
        if self.flags.contains("KEEP_DISTANCE") && distance < self.tracking_distance {
            return Flee;
        }
        Attack
    }
}
