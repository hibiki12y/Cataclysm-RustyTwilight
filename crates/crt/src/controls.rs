use anyhow::{bail, ensure, Context, Result};
use crt_core::{Action, Direction};

use crate::mission::Mission;

/// A complete, deterministic run through the northern corridor.
const DEMO: &str = "dd wwwww wwwww dddddd dddddd dddddd";

#[derive(Default, Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Move,
    Open,
    Close,
    Overmap,
    Inventory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Notice {
    Saved,
    SaveFailed,
}

/// The terminal and headless replays share the same key-to-action mapping.
pub struct Session<'a> {
    pub(crate) initial: Mission<'a>,
    pub mission: Mission<'a>,
    pub mode: Mode,
    pub guide: bool,
    pub notice: Option<Notice>,
    // Only completed actions affect the simulation. Keep one failed attempt for the status line.
    commands: String,
    committed: usize,
}

impl<'a> Session<'a> {
    pub fn new(mission: Mission<'a>) -> Self {
        Self {
            initial: mission.clone(),
            mission,
            mode: Mode::Move,
            guide: false,
            notice: None,
            commands: String::new(),
            committed: 0,
        }
    }

    pub fn commands(&self) -> &str {
        &self.commands
    }

    fn act(&mut self, key: char, action: Action) {
        self.mode = Mode::Move;
        if self.mission.phase.finished() {
            return;
        }
        self.commands.truncate(self.committed);
        match action {
            Action::Open(_) => self.commands.push('o'),
            Action::Close(_) => self.commands.push('c'),
            _ => {}
        }
        self.commands.push(key);
        self.mission.apply(action);
        if self.mission.last.is_some_and(|(_, cost)| cost > 0) {
            self.committed = self.commands.len();
        }
    }

    /// Numpad digits can be passed straight back to --replay.
    pub fn solution(&self) -> String {
        use Direction::*;
        let Some(valley) = &self.initial.valley else {
            return DEMO.into();
        };
        valley
            .solution
            .iter()
            .map(|step| match step {
                North => '8',
                NorthEast => '9',
                East => '6',
                SouthEast => '3',
                South => '2',
                SouthWest => '1',
                West => '4',
                NorthWest => '7',
            })
            .collect()
    }

    pub fn key(&mut self, key: char) -> Result<()> {
        use Direction::*;
        let key = key.to_ascii_lowercase();
        self.notice = None;
        if self.mode == Mode::Overmap && !matches!(key, 'm' | 'r') {
            bail!("close the overmap with m first");
        }
        if self.mode == Mode::Inventory && !matches!(key, 'i' | 'f' | 'r') {
            bail!("close the inventory with i first");
        }
        let direction = match key {
            'i' => {
                self.mode = if self.mode == Mode::Inventory {
                    Mode::Move
                } else {
                    Mode::Inventory
                };
                return Ok(());
            }
            'f' if self.mission.survival => {
                self.act(key, Action::Bandage);
                return Ok(());
            }
            'm' if self.mission.valley.is_some() => {
                self.mode = if self.mode == Mode::Overmap {
                    Mode::Move
                } else {
                    Mode::Overmap
                };
                return Ok(());
            }
            'g' if self.mission.valley.is_some() => {
                self.guide = !self.guide;
                self.mode = Mode::Move;
                return Ok(());
            }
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
                self.guide = false;
                self.mode = Mode::Move;
                self.commands.clear();
                self.committed = 0;
                return Ok(());
            }
            '.' | '5' => {
                self.act(key, Action::Wait);
                return Ok(());
            }
            _ => bail!("unknown key {key:?}"),
        };
        let action = match self.mode {
            Mode::Move => Action::Step(direction),
            Mode::Open => Action::Open(direction),
            Mode::Close => Action::Close(direction),
            Mode::Overmap | Mode::Inventory => unreachable!("modal input handled above"),
        };
        self.act(key, action);
        Ok(())
    }

    pub fn replay(&mut self, keys: &str) -> Result<()> {
        for (i, key) in keys.chars().enumerate() {
            if !key.is_whitespace() {
                self.key(key)
                    .with_context(|| format!("replay character {}", i + 1))?;
            }
        }
        ensure!(
            !matches!(self.mode, Mode::Open | Mode::Close),
            "expected a direction after o or c"
        );
        Ok(())
    }
}
