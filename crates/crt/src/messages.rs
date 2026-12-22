//! What the game tells the player about an action. A message is one data
//! type in both languages, so a new one needs no variant and no drawing code.
use serde::{Deserialize, Serialize};

use crate::{
    controls::Session,
    view::{
        marks::Tone,
        screen::{Line, Span},
        Language,
    },
};

/// Bytes of one language. A notice is one line on the screen.
const LIMIT: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Message {
    tone: Tone,
    ko: String,
    en: String,
}

/// Names from mods can hold anything and have any length.
fn fitted(text: &str) -> String {
    let mut clean = String::new();
    for ch in text.chars().filter(|ch| !ch.is_control()) {
        if clean.len() + ch.len_utf8() > LIMIT {
            break;
        }
        clean.push(ch);
    }
    clean
}

#[cfg_attr(not(test), allow(dead_code))] // The first list calls it.
impl Message {
    /// Never put a file path or a raw error into a message.
    pub fn new(tone: Tone, ko: &str, en: &str) -> Self {
        Self {
            tone,
            ko: fitted(ko),
            en: fitted(en),
        }
    }
}

impl Message {
    pub fn valid(&self) -> bool {
        [&self.ko, &self.en]
            .into_iter()
            .all(|text| !text.is_empty() && *text == fitted(text))
    }

    pub fn tone(&self) -> Tone {
        self.tone
    }

    pub fn line(&self, language: Language) -> Line {
        vec![Span {
            text: language.text(&self.ko, &self.en).to_owned(),
            fg: Some(self.tone.ink()),
            bg: None,
        }]
    }
}

impl Session<'_> {
    /// Report the action that was just done. This is the one way to a notice
    /// that is saved with the game. The next recorded action removes it.
    #[cfg_attr(not(test), allow(dead_code))] // The first list calls it.
    pub(crate) fn tell(&mut self, message: Message) {
        self.mission.last = None;
        self.mission.clear_work_reports();
        // A name from a mod can leave nothing to print. Say nothing then.
        self.report = Some(message).filter(Message::valid);
    }
}
