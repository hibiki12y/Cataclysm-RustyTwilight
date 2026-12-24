//! Mutation dreams loaded from BN `data/json/dreams.json`.
use anyhow::{ensure, Context, Result};
use serde::Deserialize;

use super::Catalog;

/// One BN dream record: the mutation category and strength band that can
/// trigger it, and the messages it picks from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dream {
    pub category: String,
    pub strength: u8,
    pub messages: Vec<String>,
}

#[derive(Deserialize)]
struct RawDream {
    category: String,
    strength: u8,
    messages: Vec<String>,
}

impl Dream {
    pub(super) fn read(text: &str) -> Result<Self> {
        let raw: RawDream = serde_json::from_str(text).context("invalid dream record")?;
        ensure!(!raw.category.is_empty(), "dream category is empty");
        ensure!(raw.strength > 0, "dream strength must be positive");
        ensure!(
            !raw.messages.is_empty() && raw.messages.iter().all(|m| !m.is_empty()),
            "dream must have non-empty messages"
        );
        Ok(Self {
            category: raw.category,
            strength: raw.strength,
            messages: raw.messages,
        })
    }
}

impl Catalog {
    /// Every dream loaded from the data files, in deterministic load order.
    pub fn dreams(&self) -> &[Dream] {
        &self.dreams
    }

    /// Look up one dream message by its stable catalog and message indexes.
    pub fn dream(&self, index: u16, message: u16) -> Option<(&Dream, &str)> {
        let dream = self.dreams.get(usize::from(index))?;
        let text = dream.messages.get(usize::from(message))?.as_str();
        Some((dream, text))
    }

    /// Every dream matching `category` and `strength`, with its catalog index.
    pub fn dreams_for(&self, category: &str, strength: u8) -> Vec<(u16, &Dream)> {
        self.dreams
            .iter()
            .enumerate()
            .filter_map(|(i, dream)| {
                (dream.category == category && dream.strength == strength)
                    .then(|| u16::try_from(i).ok().map(|idx| (idx, dream)))
                    .flatten()
            })
            .collect()
    }
}
