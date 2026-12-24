//! Item letters, after BN `game_inventory::reassign_letter`: `=` gives the
//! chosen carried item a letter, and `'` with a letter goes to that item.
use anyhow::{ensure, Context, Result};
use crt_core::item_letter_allowed;
use serde::{Deserialize, Serialize};

use super::{Mode, Session};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LetterPrompt {
    /// The next key becomes the letter of the chosen item. The history writes
    /// the letter as the digits of its code, because a save takes only the
    /// keys of commands: the code builds up here until Enter.
    Assign { code: u32 },
    /// The next key chooses the item with that letter.
    Jump,
}

impl Session<'_> {
    pub(super) fn begin_letter(&mut self, key: char, chosen: Option<u64>) -> Result<()> {
        let prompt = if key == '=' {
            ensure!(
                self.mode == Mode::Carried && !self.mission.phase.finished(),
                "only a carried item takes a letter"
            );
            // The letter goes to this item, however the list is sorted.
            self.menu.id = Some(chosen.context("no matching item in this list")?);
            self.menu.count = None;
            LetterPrompt::Assign { code: 0 }
        } else {
            LetterPrompt::Jump
        };
        self.menu.letter = Some(prompt);
        Ok(())
    }

    /// A key while a letter is asked for. Enter and the list keys give up,
    /// Space and Backspace take the letter away.
    pub(super) fn letter_key(&mut self, key: char) -> Result<()> {
        match self.menu.letter.context("no letter was asked for")? {
            LetterPrompt::Assign { code } => match key {
                '0'..='9' => {
                    let digit = u32::from(key) - u32::from('0');
                    let code = code * 10 + digit;
                    ensure!(code < 128, "that key cannot be an item letter");
                    self.menu.letter = Some(LetterPrompt::Assign { code });
                }
                '.' if code != 0 => self.assign_letter(code)?,
                '.' | ';' | ',' | '\n' => self.menu.letter = None,
                ' ' | '\u{8}' => self.assign_letter(u32::from(' '))?,
                key => {
                    ensure!(
                        item_letter_allowed(key),
                        "that key cannot be an item letter"
                    );
                    self.assign_letter(u32::from(key))?;
                }
            },
            LetterPrompt::Jump => {
                if !matches!(key, '.' | ';' | ',' | '\n') {
                    let world = &self.mission.world;
                    let found = world.lettered_item(key).filter(|&id| {
                        let rows = self.menu.rows(world, self.mode);
                        rows.iter().any(|it| it.id == id)
                    });
                    self.menu.id = Some(found.context("no item in this list has that letter")?);
                    self.menu.count = None;
                }
                self.menu.letter = None;
            }
        }
        Ok(())
    }

    /// Give the chosen item the letter with this code; a space takes it away.
    fn assign_letter(&mut self, code: u32) -> Result<()> {
        let letter = char::from_u32(code).filter(|&ch| ch != ' ');
        let id = self.menu.id.context("no chosen item")?;
        self.mission.world.set_item_letter(id, letter)?;
        self.menu.letter = None;
        self.record_item_work(id, &format!("={code}."));
        Ok(())
    }
}

#[cfg(test)]
#[path = "letters_tests.rs"]
mod tests;
