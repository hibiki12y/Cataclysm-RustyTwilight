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
    /// Space and Backspace take the letter away. Recorded replays encode the
    /// letter as decimal digits ended by `.` (for example `=65.`); interactive
    /// digits are ignored so Enter still cancels instead of reassigning a key.
    pub(super) fn letter_key(&mut self, key: char, origin: super::KeyOrigin) -> Result<()> {
        let replay = matches!(origin, super::KeyOrigin::Replay);
        match self.menu.letter.context("no letter was asked for")? {
            LetterPrompt::Assign { code } => match key {
                '0'..='9' if replay => {
                    let digit = u32::from(key) - u32::from('0');
                    let code = code * 10 + digit;
                    ensure!(code < 128, "that key cannot be an item letter");
                    self.menu.letter = Some(LetterPrompt::Assign { code });
                }
                '0'..='9' => {}
                '.' if replay && code != 0 => self.assign_letter(code)?,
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
                    let found = self.mission.world.lettered_item(key);
                    let found = found.filter(|&id| self.line_of(id).is_ok());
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

#[cfg(test)]
mod issue_tests {
    use crate::{
        client::{
            tests::{assert_same, Table},
            Input,
        },
        controls::{
            gear_testing::{check_frames, game},
            Session,
        },
        mission::CampaignRules,
        view::Language,
    };

    fn press(table: &mut Table, key: char, game: &mut Session<'static>) {
        table.press(Input::Char(key), game);
    }

    /// What: typing digits (`6`, `5`) and pressing Enter interactively during
    /// inventory hotkey assignment cancels instead of reassigning `A`, while
    /// the prompt and footer both say Cancel and replay of `=65.` still assigns `A`.
    /// Why: issue #313 showed interactive `6`, `5`, Enter silently moving `A`
    /// from the lighter to the pocket knife despite the "Enter cancels" hint.
    /// How: assign `A` to item 0, open `=` on item 1 (and via the `organize`
    /// selector), type `6` and `5`, verify prompt/footer wording, press Enter,
    /// confirm both letters are intact, then replay `=65.` and confirm `A` is assigned.
    #[test]
    fn interactive_digits_then_enter_cancel_while_replay_assigns_code() {
        let start = || game(CampaignRules::default(), &["lighter", "knife_folding"]);
        let (mut run, ids) = start();
        let mut table = Table::new(&run);
        press(&mut table, ';', &mut run);
        press(&mut table, '=', &mut run);
        press(&mut table, 'A', &mut run);
        assert_eq!(run.mission.world.item_letter(ids[0]), Some('A'));

        // First check the classic carried list (`;`).
        press(&mut table, ';', &mut run);
        press(&mut table, 's', &mut run);
        press(&mut table, '=', &mut run);
        press(&mut table, '6', &mut run);
        press(&mut table, '5', &mut run);
        check_frames(&run, |lang| {
            vec![lang
                .text(
                    "글자를 누르세요 (Space 지우기, Enter 취소)",
                    "Press a letter (Space clears, Enter cancels)",
                )
                .into()]
        });
        table.press(Input::Enter, &mut run);
        assert_eq!(run.menu.letter, None);
        assert_eq!(run.mission.world.item_letter(ids[0]), Some('A'));
        assert_eq!(run.mission.world.item_letter(ids[1]), None);

        // Next check the `organize` selector footer (`Cancel` / `취소`).
        run.begin_item_action("organize").unwrap();
        run.menu.id = Some(ids[1]);
        table.press(Input::Enter, &mut run);
        press(&mut table, '6', &mut run);
        press(&mut table, '5', &mut run);
        assert_eq!(run.menu.selector_confirm(Language::En), Some("Cancel"));
        assert_eq!(run.menu.selector_confirm(Language::Ko), Some("취소"));
        table.press(Input::Enter, &mut run);
        assert_eq!(run.menu.letter, None);
        assert_eq!(run.mission.world.item_letter(ids[0]), Some('A'));
        assert_eq!(run.mission.world.item_letter(ids[1]), None);
        table.press(Input::Esc, &mut run);

        let mut replayed = start().0;
        replayed
            .replay(&format!(";{}={}.", ids[1], u32::from('A')))
            .unwrap();
        assert_eq!(replayed.mission.world.item_letter(ids[1]), Some('A'));
        assert_eq!(replayed.mission.world.item_letter(ids[0]), None);
        let mut copy = start().0;
        copy.replay(run.commands()).unwrap();
        assert_same(&run, &copy, "cancel after digits replay");
    }
}
