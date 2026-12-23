//! Initial reactions to an unmodified survivor, from monster::attitude and
//! monfaction::attitude. A monster's faction and its current mood are distinct.

mod relations;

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

#[derive(Clone, Default, Debug)]
struct Faction {
    parent: String,
    relations: BTreeMap<String, FactionRelation>,
}

#[derive(Clone, Default, Debug)]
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

    /// BN first inherits source entries, then tries the target's parent.
    /// A parent's explicit "player" entry beats a child's general "human" rule.
    pub(crate) fn to_player(&self, name: &str) -> Result<FactionRelation> {
        self.between(name, "player")
    }

    /// What the faction `name` thinks of the faction `of`.
    pub(crate) fn between(&self, name: &str, of: &str) -> Result<FactionRelation> {
        let sources = self.ancestors(name)?;
        for target in self.ancestors(of)? {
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
        use MonsterAttitude::*;
        if mood.friendly {
            return Friend;
        }
        let base = mood.anger.unwrap_or(self.aggression);
        let morale = mood.morale.unwrap_or(self.morale);
        let memory = self.flags.contains("FACTION_MEMORY");
        let anger = if !memory {
            base
        } else if self.player_relation == FactionRelation::ByMood {
            base.max(mood.player_anger)
        } else {
            mood.player_anger
        };
        match self.player_relation {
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
