//! What the survivor did and suffered, counted by kind and by every detail, as
//! BN's `stats_tracker` counts its events. Nothing is summed when it is
//! recorded, so a statistic of any data set can be calculated later.

use std::{collections::BTreeMap, sync::Arc};

use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};

/// The movement mode at the start of a step.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gait {
    Walk,
    Run,
    Crouch,
    Prone,
}

impl Gait {
    /// The id that BN stores.
    pub fn id(self) -> &'static str {
        match self {
            Self::Walk => "walk",
            Self::Run => "run",
            Self::Crouch => "crouch",
            Self::Prone => "prone",
        }
    }

    pub(super) fn from_id(id: &str) -> Option<Self> {
        [Self::Walk, Self::Run, Self::Crouch, Self::Prone]
            .into_iter()
            .find(|gait| gait.id() == id)
    }
}

/// One thing that the survivor did or suffered. The order of the variants is
/// the order of the rows in a save, so new ones go at the end.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Happening {
    /// `mount` is the monster type of the mount, empty on foot.
    Move {
        terrain: String,
        mount: String,
        gait: Gait,
        underwater: bool,
        z: i8,
    },
    /// A monster that the survivor killed.
    Kill {
        monster: String,
    },
    /// A person that the survivor killed.
    KillPerson {
        name: String,
    },
    /// Hit points that were really lost.
    Hurt {
        amount: u32,
    },
    /// Hit points that were really gained. A save of BN can hold a loss: its
    /// `Character::heal` sends one for a part above its maximum.
    Healed {
        amount: i64,
    },
    Headshot,
    WokeUp,
    SkillLevel {
        skill: String,
        level: u8,
    },
    Threshold {
        category: String,
    },
    MycusThreshold,
    /// A marloss item that the survivor ate (BN `consumes_marloss_item`).
    MarlossItem {
        item: String,
    },
    /// The survivor crossed the marloss threshold (BN
    /// `crosses_marloss_threshold`).
    MarlossThreshold,
    ExhumesGrave,
    TriggersAlarm,
    /// A triffid grove collapsed after its heart died (BN
    /// `destroys_triffid_grove`, `#485`).
    DestroysTriffidGrove,
}

/// Longest id or name in a row, in bytes.
const NAME: usize = 256;
/// BN `OVERMAP_DEPTH` and `OVERMAP_HEIGHT`.
pub(super) const DEPTH: i8 = 10;
/// BN `MAX_SKILL`.
pub(super) const MAX_LEVEL: u8 = 10;

pub(super) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= NAME && !name.chars().any(char::is_control)
}

impl Happening {
    /// Whether play or an import of BN can have recorded this.
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Move {
                terrain, mount, z, ..
            } => {
                valid_name(terrain)
                    && (mount.is_empty() || valid_name(mount))
                    && (-DEPTH..=DEPTH).contains(z)
            }
            Self::Kill { monster: name }
            | Self::KillPerson { name }
            | Self::Threshold { category: name }
            | Self::MarlossItem { item: name } => valid_name(name),
            Self::Hurt { amount } => *amount > 0,
            Self::Healed { amount } => *amount != 0,
            Self::SkillLevel { skill, level } => {
                valid_name(skill) && (1..=MAX_LEVEL).contains(level)
            }
            Self::Headshot
            | Self::WokeUp
            | Self::MycusThreshold
            | Self::MarlossThreshold
            | Self::ExhumesGrave
            | Self::TriggersAlarm
            | Self::DestroysTriffidGrove => true,
        }
    }
}

/// The counters of one survivor, and the time that passed before an import.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Statistics {
    #[serde(default, with = "rows", skip_serializing_if = "no_rows")]
    rows: Arc<BTreeMap<Happening, u64>>,
    /// Seconds between the cataclysm and the start of this game.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(super) survived_before: u64,
    /// Seconds that the survivor was played in BN before the import.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(super) played_before: u64,
    /// Achieved goal timestamps (`seconds_survived`), keyed by achievement id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) achievements: BTreeMap<String, u64>,
}

fn no_rows(rows: &Arc<BTreeMap<Happening, u64>>) -> bool {
    rows.is_empty()
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// JSON maps need text keys, so the rows are a list of pairs.
mod rows {
    use super::{Arc, BTreeMap, Happening};
    use serde::{de::Error, Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        rows: &Arc<BTreeMap<Happening, u64>>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        to.collect_seq(rows.iter())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Arc<BTreeMap<Happening, u64>>, D::Error> {
        let mut rows = BTreeMap::new();
        for (event, count) in Vec::<(Happening, u64)>::deserialize(from)? {
            if count == 0 || rows.insert(event, count).is_some() {
                return Err(D::Error::custom("empty or repeated statistics row"));
            }
        }
        Ok(Arc::new(rows))
    }
}

impl Statistics {
    /// The world is cloned for most actions, so the rows are shared until one
    /// of the copies records something.
    pub(in crate::world) fn add(&mut self, event: Happening, times: u64) {
        if times == 0 {
            return;
        }
        let count = Arc::make_mut(&mut self.rows).entry(event).or_insert(0);
        *count = count.saturating_add(times);
    }

    /// Every counter, in the order of the save.
    pub fn rows(&self) -> impl Iterator<Item = (&Happening, u64)> {
        self.rows.iter().map(|(event, &count)| (event, count))
    }

    /// How many monsters of each type the survivor killed, ordered by id.
    pub fn kills(&self) -> impl Iterator<Item = (&str, u64)> {
        self.rows().filter_map(|(event, count)| match event {
            Happening::Kill { monster } => Some((monster.as_str(), count)),
            _ => None,
        })
    }

    /// The people that the survivor killed, by name.
    pub fn people(&self) -> impl Iterator<Item = (&str, u64)> {
        self.rows().filter_map(|(event, count)| match event {
            Happening::KillPerson { name } => Some((name.as_str(), count)),
            _ => None,
        })
    }

    /// Achieved goal timestamps (`seconds_survived`), keyed by achievement id.
    pub fn achievements(&self) -> &BTreeMap<String, u64> {
        &self.achievements
    }

    /// Record a newly completed achievement at `at_seconds`. Returns true if
    /// it was not already recorded.
    pub(in crate::world) fn record_achievement(&mut self, id: String, at_seconds: u64) -> bool {
        if self.achievements.contains_key(&id) {
            return false;
        }
        self.achievements.insert(id, at_seconds);
        true
    }

    /// Whether every counter of `other` is here at least as high, and every
    /// completed achievement is still present with the same timestamp.
    pub(super) fn holds(&self, other: &Self) -> bool {
        other
            .rows
            .iter()
            .all(|(event, &n)| self.rows.get(event).is_some_and(|&here| here >= n))
            && other
                .achievements
                .iter()
                .all(|(id, &t)| self.achievements.get(id) == Some(&t))
    }

    pub(in crate::world) fn check(&self) -> Result<()> {
        ensure!(
            self.rows.keys().all(Happening::valid),
            "invalid statistics row"
        );
        ensure!(
            self.achievements.keys().all(|id| valid_name(id)),
            "invalid achievement id"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: the save form of the counters. Why: a zero or a repeated row is
    /// not something that play writes. How: write, read back and tamper.
    #[test]
    fn rows_are_saved_as_pairs_and_checked_on_reading() {
        let mut stats = Statistics::default();
        assert_eq!(serde_json::to_string(&stats).unwrap(), "{}");
        stats.add(Happening::WokeUp, 0);
        assert_eq!(stats, Statistics::default());
        stats.add(Happening::Hurt { amount: 3 }, 2);
        stats.add(Happening::Headshot, 1);
        stats.add(Happening::Headshot, u64::MAX);
        let text = serde_json::to_string(&stats).unwrap();
        assert_eq!(
            text,
            format!(
                r#"{{"rows":[[{{"hurt":{{"amount":3}}}},2],["headshot",{}]]}}"#,
                u64::MAX
            )
        );
        assert_eq!(serde_json::from_str::<Statistics>(&text).unwrap(), stats);
        for bad in [
            r#"{"rows":[["headshot",0]]}"#,
            r#"{"rows":[["headshot",1],["headshot",1]]}"#,
            r#"{"rows":[["fly",1]]}"#,
            r#"{"rows":[],"extra":1}"#,
        ] {
            assert!(serde_json::from_str::<Statistics>(bad).is_err(), "{bad}");
        }
    }

    /// What: the ranges of a restored row. Why: a save can be edited. How: one
    /// row outside of each range.
    #[test]
    fn a_row_out_of_range_is_invalid() {
        let step = |z, terrain: &str| Happening::Move {
            terrain: terrain.into(),
            mount: String::new(),
            gait: Gait::Walk,
            underwater: false,
            z,
        };
        assert!(step(-10, "t_floor").valid() && step(10, "t_floor").valid());
        for bad in [
            step(11, "t_floor"),
            step(0, ""),
            Happening::Kill {
                monster: String::new(),
            },
            Happening::KillPerson {
                name: "a\nb".into(),
            },
            Happening::Hurt { amount: 0 },
            Happening::Healed { amount: 0 },
            Happening::SkillLevel {
                skill: "gun".into(),
                level: 11,
            },
        ] {
            assert!(!bad.valid(), "{bad:?}");
        }
    }
}
