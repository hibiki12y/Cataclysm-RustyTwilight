use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Direction};

use crate::mission::Mission;

/// A complete, deterministic run through the northern corridor.
pub const DEMO: &str = "dd wwwww wwwww dddddd dddddd dddddd";

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    #[default]
    Move,
    Open,
    Close,
}

/// The terminal and headless replays share the same key-to-action mapping.
pub struct Session<'a> {
    initial: Mission<'a>,
    pub mission: Mission<'a>,
    pub mode: Mode,
}

impl<'a> Session<'a> {
    pub fn new(mission: Mission<'a>) -> Self {
        Self {
            initial: mission.clone(),
            mission,
            mode: Mode::Move,
        }
    }

    pub fn key(&mut self, key: char) -> Result<()> {
        use Direction::*;
        let direction = match key.to_ascii_lowercase() {
            'w' | 'k' | '8' => North,
            'u' | '9' => NorthEast,
            'd' | 'l' | '6' => East,
            'n' | '3' => SouthEast,
            's' | 'j' | '2' => South,
            'b' | '1' => SouthWest,
            'a' | 'h' | '4' => West,
            'y' | '7' => NorthWest,
            'o' => {
                self.mode = Mode::Open;
                return Ok(());
            }
            'c' => {
                self.mode = Mode::Close;
                return Ok(());
            }
            'r' => {
                self.mission = self.initial.clone();
                self.mode = Mode::Move;
                return Ok(());
            }
            '.' | '5' => {
                self.mode = Mode::Move;
                self.mission.apply(Action::Wait);
                return Ok(());
            }
            _ => bail!("unknown key {key:?}"),
        };
        self.mission.apply(match std::mem::take(&mut self.mode) {
            Mode::Move => Action::Step(direction),
            Mode::Open => Action::Open(direction),
            Mode::Close => Action::Close(direction),
        });
        Ok(())
    }

    pub fn replay(&mut self, keys: &str) -> Result<()> {
        for (i, key) in keys.chars().enumerate() {
            if !key.is_whitespace() {
                self.key(key)
                    .with_context(|| format!("replay character {}", i + 1))?;
            }
        }
        ensure!(self.mode == Mode::Move, "expected a direction after o or c");
        Ok(())
    }
}
