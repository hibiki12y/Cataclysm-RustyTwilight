//! BN's `score` records (`data/json/scores.json`) and the words of one score
//! (`score::description` in `src/event/event_statistics.cpp`).

use anyhow::{Context, Result};
use serde_json::Value;

use super::optional::{self, Layers};
use crate::StatisticValue;

/// The statistics rows give the words that a score without its own uses.
pub(crate) static RECORDS: optional::Selection = optional::all(&["score", "event_statistic"]);

#[derive(Clone, Debug)]
struct Score {
    id: String,
    statistic: String,
    /// A format with `%s` or `%1$s` for the value.
    description: Option<String>,
}

/// The name of a statistic for one and for another number.
#[derive(Clone, Debug)]
struct Noun {
    statistic: String,
    one: String,
    many: String,
}

/// The loaded scores in the order of the data.
#[derive(Debug, Default)]
pub struct ScoresCatalog {
    scores: Vec<Score>,
    nouns: Vec<Noun>,
}

/// One score with its value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScoreLine {
    pub statistic: String,
    pub value: String,
    /// BN's English line.
    pub english: String,
    /// The score has words of its own, which no built-in name replaces.
    pub custom: bool,
}

/// A plain text or BN's object with singular and plural forms.
fn translation(value: &Value) -> Option<(String, String)> {
    if let Some(text) = value.as_str() {
        return Some((text.to_owned(), format!("{text}s")));
    }
    let part = |key: &str| value.get(key).and_then(Value::as_str);
    let one = part("str").or_else(|| part("str_sp"))?;
    let many = part("str_pl").or_else(|| part("str_sp"));
    let many = many.map_or_else(|| format!("{one}s"), str::to_owned);
    Some((one.to_owned(), many))
}

impl ScoresCatalog {
    pub(crate) fn load_layers(data: Layers) -> Result<Self> {
        let (rows, _) = data.rows_and_base_len(&RECORDS)?;
        Self::from_rows(&rows)
    }

    /// A later record replaces the one with the same id, as a mod does.
    fn from_rows(rows: &[Value]) -> Result<Self> {
        let mut result = Self::default();
        for row in rows {
            let id = optional::id(row)?;
            let words = row.get("description").and_then(translation);
            if row["type"] == "score" {
                let statistic = row.get("statistic").and_then(Value::as_str);
                let statistic = statistic
                    .with_context(|| format!("score {id}: missing statistic"))?
                    .to_owned();
                let score = Score {
                    id: id.to_owned(),
                    statistic,
                    description: words.map(|(one, _)| one),
                };
                match result.scores.iter_mut().find(|s| s.id == id) {
                    Some(old) => *old = score,
                    None => result.scores.push(score),
                }
            } else if let Some((one, many)) = words {
                result.nouns.retain(|n| n.statistic != id);
                result.nouns.push(Noun {
                    statistic: id.to_owned(),
                    one,
                    many,
                });
            }
        }
        Ok(result)
    }

    /// The words of BN's data for a statistic, for one or for many.
    /// Every statistic with a name, by its id.
    pub fn statistics(&self) -> impl Iterator<Item = &str> {
        self.nouns.iter().map(|noun| noun.statistic.as_str())
    }

    pub fn statistic_name(&self, id: &str, one: bool) -> Option<&str> {
        let noun = self.nouns.iter().find(|n| n.statistic == id)?;
        Some(if one { &noun.one } else { &noun.many })
    }

    /// The scores that have a value. `value` returns None for a statistic that
    /// is not counted.
    pub fn lines(&self, value: impl Fn(&str) -> Option<StatisticValue>) -> Vec<ScoreLine> {
        let line = |score: &Score| {
            let found = value(&score.statistic)?;
            let one = found == StatisticValue::Number(1);
            let value = match found {
                StatisticValue::Number(n) => n.to_string(),
                StatisticValue::Flag(flag) => u8::from(flag).to_string(),
                StatisticValue::Text(text) => text,
            };
            let english =
                match &score.description {
                    Some(format) => format.replace("%1$s", &value).replace("%s", &value),
                    None => {
                        let noun = self.nouns.iter().find(|n| n.statistic == score.statistic);
                        let noun = noun.map_or(score.statistic.as_str(), |n| {
                            if one {
                                &n.one
                            } else {
                                &n.many
                            }
                        });
                        format!("{value} {noun}")
                    }
                };
            Some(ScoreLine {
                statistic: score.statistic.clone(),
                value,
                english,
                custom: score.description.is_some(),
            })
        };
        self.scores.iter().filter_map(line).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What: the words of a score. Why: BN puts the value before the plural
    /// noun of the statistic, unless the score has a format of its own, and
    /// leaves out a statistic without a value. How: three scores from rows.
    #[test]
    fn a_score_line_follows_bn() {
        let catalog = ScoresCatalog::from_rows(&[
            json!({"id": "moves", "type": "event_statistic",
                "description": {"str": "square moved", "str_pl": "squares moved"}}),
            json!({"id": "a", "type": "score", "statistic": "moves"}),
            json!({"id": "b", "type": "score", "statistic": "moves",
                "description": "Walked %1$s times"}),
            json!({"id": "c", "type": "score", "statistic": "missing"}),
        ])
        .unwrap();
        for (n, plain) in [(1, "1 square moved"), (7, "7 squares moved")] {
            let lines = catalog.lines(|id| (id == "moves").then_some(StatisticValue::Number(n)));
            let english: Vec<_> = lines.iter().map(|l| l.english.as_str()).collect();
            assert_eq!(english, [plain, format!("Walked {n} times").as_str()]);
        }
    }
}
