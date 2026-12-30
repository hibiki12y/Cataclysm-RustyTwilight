//! Topic names match BN's mission::dialogue_for_topic. Reading a line never
//! invokes the associated mission effects, checks a trial or changes a reward.

use super::{
    data::text,
    talk::speech::{tag, Phrase, Speech, Word},
    MissionDefinition, World,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MissionTopic {
    Describe,
    Offer,
    Accepted,
    Rejected,
    Advice,
    Inquire,
    Success,
    SuccessLie,
    Failure,
}

impl MissionDefinition {
    /// Blank and malformed entries must not turn an inquiry, refusal or
    /// failure into the original job offer. Only a description may substitute
    /// for the introduction of a mission without scripted dialogue.
    pub fn mission_line(&self, topic: MissionTopic) -> Option<&str> {
        use MissionTopic::*;
        let raw = match topic {
            Describe => &self.describe,
            Offer => &self.offer,
            Accepted => &self.events.accepted,
            Rejected => &self.rejected,
            Advice => &self.advice,
            Inquire => &self.events.inquire,
            Success => &self.success,
            SuccessLie => &self.success_lie,
            Failure => &self.events.failure,
        };
        (!raw.trim().is_empty() && !raw.chars().any(|c| c.is_control() && !c.is_whitespace()))
            .then_some(raw.as_str())
    }

    /// Export exactly the available source topics. A missing response does
    /// not authorize a substitute line or a successful mission action.
    pub fn dialogue(&self) -> BTreeMap<MissionTopic, &str> {
        use MissionTopic::*;
        [
            Describe, Offer, Accepted, Rejected, Advice, Inquire, Success, SuccessLie, Failure,
        ]
        .into_iter()
        .filter_map(|topic| self.mission_line(topic).map(|line| (topic, line)))
        .collect()
    }
}

fn readable(line: &str) -> bool {
    !line.trim().is_empty() && !line.contains(['<', '>']) && !line.chars().any(char::is_control)
}

/// Resolve just the tags used by a mission. Prefer a concrete variant so a
/// recursive snippet cannot change the length of a reopened reading page.
pub(super) fn snippets(rows: &[Value]) -> BTreeMap<String, String> {
    let mut used = BTreeSet::new();
    for job in rows
        .iter()
        .filter(|row| row["type"] == "mission_definition")
    {
        for value in job["dialogue"]
            .as_object()
            .into_iter()
            .flat_map(|d| d.values())
        {
            for part in text(value).split_inclusive('>') {
                if let Some(i) = part.rfind('<') {
                    used.insert(&part[i..]);
                }
            }
        }
    }
    rows.iter()
        .filter(|row| row["type"] == "snippet")
        .filter_map(|row| {
            let tag = row["category"].as_str()?;
            if !used.contains(tag) {
                return None;
            }
            let line = super::data::effects(&row["text"])
                .map(text)
                .find(|s| readable(s))?;
            Some((tag.to_owned(), line.to_owned()))
        })
        .collect()
}

impl World<'_> {
    /// Use the same substitution for display and scroll bounds. Raw mission
    /// queries keep the original snippet keys for comparison with BN.
    pub fn mission_speech(&self, line: &str) -> Speech {
        Speech {
            phrases: vec![self.mission_phrase(line)],
            ..Speech::default()
        }
    }

    pub(super) fn mission_phrase(&self, line: &str) -> Phrase {
        let mut phrase = Phrase::from(line);
        let snippets = self.community.as_ref().map(|c| &c.data.0.mission_snippets);
        let mut from = 0;
        while let Some(at) = tag(line, from) {
            from = at.end;
            if let Some((tag, text)) = snippets.and_then(|s| s.get_key_value(&line[at])) {
                let word = Word::Phrase(text.as_str().into());
                phrase.words.push((tag.clone(), word));
            }
        }
        phrase
    }

    /// The same in English.
    pub fn mission_text<'a>(&self, line: &'a str) -> std::borrow::Cow<'a, str> {
        let mut out = std::borrow::Cow::Borrowed(line);
        if let Some(c) = self.community.as_ref().filter(|_| line.contains('<')) {
            for (tag, replacement) in &c.data.0.mission_snippets {
                if out.contains(tag) {
                    out = std::borrow::Cow::Owned(out.replace(tag, replacement));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::CommunityCatalog;
    use super::MissionTopic::*;
    use serde_json::json;
    use std::path::Path;

    /// Compare every BN topic with the original mission JSON, including the
    /// data-only lie response. A scenario with no dialogue must stay silent.
    #[test]
    fn mission_dialogue_matches_the_checkout() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let rows = crate::catalog::optional::load(
            &root,
            &crate::catalog::optional::all(&["mission_definition"]),
        )
        .unwrap();
        let mut scripted = 0;
        for row in &rows {
            let catalog = CommunityCatalog::from_json(&row.to_string()).unwrap();
            let job = &catalog.missions()[row["id"].as_str().unwrap()];
            if let Some(expected) = row.get("dialogue") {
                assert_eq!(json!(job.dialogue()), *expected, "{}", job.id);
                scripted += 1;
            } else {
                assert!(job.dialogue().is_empty(), "{}", job.id);
            }
        }
        assert_eq!((scripted, rows.len()), (163, 177));
    }

    /// Reject whitespace, control sequences and wrong JSON shapes without
    /// borrowing an earlier stage's valid speech or losing translated text.
    #[test]
    fn mission_dialogue_keeps_each_response_separate() {
        let row = json!({
            "type":"mission_definition","id":"job","goal":"MGOAL_FIND_ITEM","item":"rock","value":10,
            "dialogue":{"describe":{"str":"Help?"},"offer":"Bring a rock.",
                        "advice":{"str_sp":"On the shore."},"inquire":"   ","success":false,
                        "accepted":{"str":9},"rejected":["stale"],"failure":"\u{1b}[31m"}
        });
        let catalog = CommunityCatalog::from_json(&row.to_string()).unwrap();
        let job = &catalog.missions()["job"];
        assert_eq!(job.dialogue().len(), 3);
        assert_eq!(job.mission_line(Describe), Some("Help?"));
        assert_eq!(job.mission_line(Advice), Some("On the shore."));
        assert_eq!(job.mission_line(Offer), Some("Bring a rock."));
        for topic in [Accepted, Rejected, Inquire, Success, SuccessLie, Failure] {
            assert_eq!(job.mission_line(topic), None);
        }
    }
}
