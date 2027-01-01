//! What the game tells the player about an action. A message is one data
//! type in both languages, so a new one needs no variant and no drawing code.
//! The [`History`] keeps the latest messages for the message list.
use std::collections::VecDeque;

use anyhow::{ensure, Result};
use crt_core::MOVES_PER_TURN;
use serde::{Deserialize, Serialize};

use crate::{
    controls::{Mode, Notice, Session},
    view::{
        marks::Tone,
        messages::news,
        screen::{unprintable, Line, Span},
        Language,
    },
};

/// Bytes of an ordinary message in one language.
const LIMIT: usize = 512;
/// BN counts Unicode characters before the game adds quotation marks.
pub(crate) const SPEECH_LENGTH: usize = 128;
const YELL_PREFIX: &str = "You yell \"";
/// Messages that a game keeps, as many as BN does by default.
pub(crate) const HISTORY: usize = 255;
/// A message that comes again within three turns only raises the count.
const REPEAT: u64 = 3 * MOVES_PER_TURN as u64;
/// Rows of a list are JSON numbers, which are exact up to here in a browser.
const LAST_ROW: u64 = 1 << 53;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Message {
    tone: Tone,
    ko: String,
    en: String,
    /// Retain the source of a zone report so ownership can be checked after loading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    zone: Option<u64>,
    /// Look up an item's original use_action when displaying a saved message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transform: Option<Box<TransformSource>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransformSource {
    item: String,
    action: String,
}

impl TransformSource {
    fn valid(&self) -> bool {
        [&self.item, &self.action]
            .into_iter()
            .all(|id| !id.is_empty() && id.len() <= LIMIT && !id.contains(unprintable))
    }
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

/// Use the same bound for the editor, recorded actions and saved messages.
pub(crate) fn valid_speech(text: &str) -> bool {
    text.len() <= 4 * SPEECH_LENGTH
        && text.chars().count() <= SPEECH_LENGTH
        && !text.contains(unprintable)
}

impl Message {
    /// Never put a file path or a raw error into a message.
    pub fn new(tone: Tone, ko: &str, en: &str) -> Self {
        Self {
            tone,
            ko: fitted(ko),
            en: fitted(en),
            zone: None,
            transform: None,
        }
    }

    /// Several lines of one action in their order, with the gravest tone.
    pub(crate) fn joined(lines: &[Self]) -> Option<Self> {
        let tone = [Tone::Danger, Tone::Warn]
            .into_iter()
            .find(|&tone| lines.iter().any(|line| line.tone == tone))
            .or(lines.first().map(|line| line.tone))?;
        let text = |of: fn(&Self) -> &str| lines.iter().map(of).collect::<Vec<_>>().join(" ");
        Some(Self::new(
            tone,
            &text(|line| &line.ko),
            &text(|line| &line.en),
        ))
    }

    /// A full sentence can use all 512 bytes before its localized framing.
    pub(crate) fn yell(text: &str) -> Self {
        debug_assert!(valid_speech(text));
        Self {
            tone: Tone::Plain,
            ko: format!("“{text}” 하고 외칩니다."),
            en: format!("{YELL_PREFIX}{text}\""),
            zone: None,
            transform: None,
        }
    }

    pub(crate) fn for_transform(mut self, item: &str, action: &str) -> Self {
        let source = TransformSource {
            item: item.to_owned(),
            action: action.to_owned(),
        };
        if source.valid() {
            self.transform = Some(Box::new(source));
        }
        self
    }

    pub(crate) fn for_zone(mut self, id: u64) -> Self {
        self.zone = Some(id);
        self
    }

    /// Reports about a deleted zone remain in the journal. A zone that
    /// belongs to another faction must not reveal its name in the log.
    pub(crate) fn visible(&self, world: &crt_core::World<'_>) -> bool {
        self.zone
            .and_then(|id| world.loot_zone(id))
            .map_or(true, |zone| zone.yours())
    }

    pub fn valid(&self) -> bool {
        if self
            .transform
            .as_ref()
            .is_some_and(|source| !source.valid())
        {
            return false;
        }
        // Keep the existing save format. Only an exact rendering of the
        // same valid sentence in both languages may exceed the normal limit.
        if self.ko.len() > LIMIT || self.en.len() > LIMIT {
            return self
                .en
                .strip_prefix(YELL_PREFIX)
                .and_then(|line| line.strip_suffix('"'))
                .is_some_and(|text| valid_speech(text) && Self::yell(text) == *self);
        }
        [&self.ko, &self.en]
            .into_iter()
            .all(|text| !text.is_empty() && *text == fitted(text))
    }

    pub fn tone(&self) -> Tone {
        self.tone
    }

    pub fn text(&self, language: Language) -> &str {
        language.text(&self.ko, &self.en)
    }

    /// Keep the bilingual checkpoint independent of the reader's catalogs.
    pub fn display(&self, world: &crt_core::World, language: Language) -> String {
        if let Some(source) = &self.transform {
            if let Some(text) = crate::view::uses::transform_translation(
                world,
                language,
                &source.item,
                &source.action,
            ) {
                return fitted(&text);
            }
        }
        self.text(language).to_owned()
    }

    pub fn line(&self, world: &crt_core::World, language: Language) -> Line {
        vec![Span {
            text: self.display(world, language),
            fg: Some(self.tone.ink()),
            bg: None,
        }]
    }
}

/// One line of the message list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// Elapsed moves when the message came, for a repeated one the last time.
    pub at: u64,
    #[serde(default = "once", skip_serializing_if = "is_once")]
    pub count: u32,
    pub message: Message,
}

fn once() -> u32 {
    1
}

fn is_once(count: &u32) -> bool {
    *count == 1
}

fn is_zero(count: &u64) -> bool {
    *count == 0
}

/// What a recorded action has to tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// Its own result and reports.
    Result,
    /// Only what happened meanwhile. A setting that takes no time leaves the
    /// result of the action before it on the screen, and that is no news.
    Setting,
    /// Running or walking. `again` says that nothing was done since the last
    /// change. The record keeps one key for three such changes, so only the
    /// latest of them stays in the log, in live play as in a replay.
    Pace { again: bool },
}

/// The latest messages, oldest first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct History {
    /// Messages that are not kept any more. A row keeps its id this way.
    #[serde(default, skip_serializing_if = "is_zero")]
    gone: u64,
    #[serde(default, skip_serializing_if = "VecDeque::is_empty")]
    entries: VecDeque<Entry>,
    /// Free observations can separate two pace keys in the same command run.
    /// Never discard the observed square when replacing a repeated pace message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    observation: bool,
    /// An action was recorded and its messages are not written down yet.
    #[serde(skip)]
    due: Option<Told>,
    /// The time of the last action that was looked at. Wounds and other
    /// events of the world stay readable through actions that take no time.
    #[serde(skip)]
    seen: u64,
}

impl History {
    /// There is nothing to save. The fields that are not saved do not count.
    pub fn is_empty(&self) -> bool {
        self.gone == 0 && self.entries.is_empty()
    }

    /// The row ids and the messages, newest first.
    pub fn rows(&self) -> impl Iterator<Item = (u64, &Entry)> {
        let entries = self.entries.iter().enumerate().rev();
        entries.map(|(i, entry)| (self.gone + i as u64 + 1, entry))
    }

    /// Called for each recorded action, before its reports are complete.
    pub fn expect(&mut self, told: Told) {
        self.due = Some(told);
    }

    fn add(&mut self, at: u64, message: Message) {
        // A name from a mod can leave nothing to print.
        if !message.valid() {
            return;
        }
        if let Some(last) = self.entries.back_mut() {
            if last.message == message && at <= last.at.saturating_add(REPEAT) {
                last.count = last.count.saturating_add(1);
                last.at = at;
                return;
            }
        }
        self.push(at, message);
    }

    /// Begin a new line.
    fn push(&mut self, at: u64, message: Message) {
        self.entries.push_back(Entry {
            at,
            count: 1,
            message,
        });
        if self.entries.len() > HISTORY {
            self.entries.pop_front();
            self.gone += 1;
        }
    }

    /// Remove one count of the last line, which a longer one replaces.
    fn take_back(&mut self, line: &Message) {
        match self.entries.back_mut() {
            Some(last) if last.message == *line && last.count > 1 => last.count -= 1,
            Some(last) if last.message == *line => drop(self.entries.pop_back()),
            _ => {}
        }
    }

    /// Forget all messages. A later one gets a new row id.
    pub fn clear(&mut self) {
        self.gone += self.entries.len() as u64;
        self.entries.clear();
        self.observation = false;
    }

    /// Continue a saved history at the time of the restored world.
    pub fn restore(&self, now: u64) -> Result<Self> {
        let times = || self.entries.iter().map(|entry| entry.at);
        ensure!(
            self.entries.len() <= HISTORY
                && (!self.observation || !self.entries.is_empty())
                && self.gone < LAST_ROW
                && times().zip(times().skip(1)).all(|(a, b)| a <= b)
                && times().all(|at| at <= now)
                && self
                    .entries
                    .iter()
                    .all(|entry| entry.count > 0 && entry.message.valid()),
            "invalid saved messages"
        );
        Ok(Self {
            seen: now,
            ..self.clone()
        })
    }
}

impl Session<'_> {
    /// Keep row ids stable across both the full log and the browser sidebar.
    /// No message was dropped or forgotten since the game began.
    pub(crate) fn whole_history(&self) -> bool {
        self.history.gone == 0
    }

    pub(crate) fn visible_messages(&self) -> impl Iterator<Item = (u64, &Entry)> {
        self.history
            .rows()
            .filter(|(_, entry)| entry.message.visible(&self.mission.world))
    }

    /// A description belongs in the message log and at the foot of the
    /// map, without changing the last action, consuming time or recording a key.
    pub(crate) fn observe_message(&mut self, message: Message) {
        if message.valid() {
            self.history
                .add(self.mission.world.elapsed_moves(), message.clone());
            self.history.observation = true;
            self.notice = Some(Notice::Kept(message));
        }
    }

    /// Report the action that was just done. This is the one way to a notice
    /// that is saved with the game. The next recorded action removes it.
    pub(crate) fn tell(&mut self, message: Message) {
        self.mission.last = None;
        self.mission.clear_work_reports();
        // A name from a mod can leave nothing to print. Say nothing then.
        self.report = Some(message).filter(Message::valid);
    }
    /// Write down what the recorded action told the player. Every action
    /// comes here once, after all of its reports are in place.
    pub(crate) fn remember(&mut self) {
        let Some(told) = self.history.due.take() else {
            return;
        };
        let now = self.mission.world.elapsed_moves();
        let passed = now > self.history.seen;
        // The map shows advice, such as how to break free, in place of the
        // result of the action. No other screen does.
        let mode = std::mem::replace(&mut self.mode, Mode::Overmap);
        let mut news = news(self, passed, told != Told::Setting).lines;
        self.mode = mode;
        news.extend(self.world_news());
        for (at, _) in &mut news {
            // A pickup, dose or other immediate action can queue its own
            // report before paying its cost. It belongs to the result.
            if *at <= self.history.seen || *at > now {
                *at = now;
            }
        }
        // Keep the usual order on a tie and merge repeated lines only after
        // ordering events, so the three-turn window uses the actual gap.
        news.sort_by_key(|(at, _)| *at);
        self.history.seen = now;
        if told == (Told::Pace { again: true }) && !self.history.observation {
            self.history.entries.pop_back();
        }
        self.history.observation = false;
        if let Some(line) = self.continued.take() {
            self.history.take_back(&line);
        }
        for (at, message) in news {
            if matches!(told, Told::Pace { .. }) {
                // Never counted, so that the next change can replace it.
                self.history.push(at, message);
            } else {
                self.history.add(at, message);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/messages.rs"]
mod tests;
