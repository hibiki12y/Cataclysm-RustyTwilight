//! Parameters of `train_skill_actor` and `musical_instrument_actor`
//! (iuse_actor.cpp). Parsing only.

use anyhow::Result;
use serde::Serialize;
use serde_json::Value;

use super::{field, required, turns};

/// One session of practice with a training item.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SkillPractice {
    pub skill: String,
    pub min_level: i32,
    pub xp: i32,
    pub xp_chance: i32,
    pub max_level: i32,
    pub fatigue: i32,
    pub interval_minutes: i32,
    #[serde(skip)]
    pub message: String,
}

impl SkillPractice {
    pub(super) fn read(value: &Value) -> Result<Self> {
        let number = |key| Ok::<i32, anyhow::Error>(field(value, key)?.unwrap_or(0));
        Ok(Self {
            skill: required(value, "training_skill")?,
            min_level: number("training_skill_min_level")?,
            xp: number("training_skill_xp")?,
            xp_chance: number("training_skill_xp_chance")?,
            max_level: number("training_skill_max_level")?,
            fatigue: number("training_skill_fatigue")?,
            interval_minutes: number("training_skill_interval")?,
            message: required(value, "training_msg")?,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Instrument {
    pub volume: i32,
    pub fun: i32,
    pub fun_bonus: i32,
    pub speed_penalty: i32,
    /// How often a description is shown.
    pub description_seconds: i64,
    #[serde(skip)]
    pub player_texts: Vec<String>,
    #[serde(skip)]
    pub npc_texts: Vec<String>,
}

impl Instrument {
    pub(super) fn read(value: &Value) -> Result<Self> {
        let texts = |key| Ok::<Vec<String>, anyhow::Error>(field(value, key)?.unwrap_or_default());
        Ok(Self {
            volume: required(value, "volume")?,
            fun: required(value, "fun")?,
            fun_bonus: field(value, "fun_bonus")?.unwrap_or(0),
            // The class default 0 is always overwritten by this 10.
            speed_penalty: field(value, "speed_penalty")?.unwrap_or(10),
            description_seconds: turns(&required::<Value>(value, "description_frequency")?)?,
            player_texts: texts("player_descriptions")?,
            npc_texts: texts("npc_descriptions")?,
        })
    }
}
