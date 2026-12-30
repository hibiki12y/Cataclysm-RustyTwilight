//! The question before taking somebody else's things, BN `query_thief`, and
//! what witnesses say.
use crt_core::{Action, ThiefMode};

use super::{direction_for_key, Message, Mode, Notice, Session, Tone};
use crate::view::names::{resident_names, said_languages};

/// What waits for the answer to the question.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Held {
    /// An action of a list or a direction.
    Act { key: char, action: Action },
    /// A key of the vehicle menu, which keeps its own choice.
    Vehicle { key: char },
    /// A key of an item list, which keeps its own row.
    Item { key: char },
}

impl Session<'_> {
    /// Older saves kept Always in the world but left the refused door and
    /// its answer in the replaceable command tail. Never execute that tail.
    pub(super) fn pending_door_setting(&self, tail: &str) -> bool {
        let world = &self.mission.world;
        let action = match tail.as_bytes() {
            [b'o', b'.', b'a'] if self.mission.scenario_world() => Some(Action::OpenHere),
            [b'o', key, b'a'] => direction_for_key(char::from(*key)).map(Action::Open),
            [b'c', key, b'a'] => direction_for_key(char::from(*key)).map(Action::Close),
            _ => None,
        };
        action.is_some_and(|a| {
            world.thief_mode() == ThiefMode::Always && world.theft_question(a).is_some()
        })
    }

    /// Show the question and hold the action.
    pub(crate) fn ask_theft(&mut self, held: Held, owner: &str) {
        self.theft = Some((held, self.owner_names(owner)));
        self.repeat_theft_question();
    }

    /// The group that owns something, in Korean and English.
    fn owner_names(&self, owner: &str) -> [String; 2] {
        said_languages().map(|language| language.faction_name(&self.mission.world, owner))
    }

    fn repeat_theft_question(&mut self) {
        let Some((_, [name_ko, name])) = &self.theft else {
            return;
        };
        self.notice = Some(Notice::Kept(Message::new(
            Tone::Warn,
            &format!("절도입니다. y예 n아니오 a항상 v안함 ({name_ko})"),
            &format!("Theft? y yes n no a always v never ({name})"),
        )));
    }

    /// Nobody asks again after "never": say why nothing happens.
    pub(crate) fn refuse_theft(&mut self, owner: &str) {
        let [name_ko, name] = self.owner_names(owner);
        self.notice = Some(Notice::Kept(Message::new(
            Tone::Warn,
            &format!("남의 것은 건드리지 않습니다. ({name_ko})"),
            &format!("You leave their things alone. ({name})"),
        )));
    }

    /// A scenario door direction has already been chosen. Declining ends
    /// that action, while item and vehicle menus keep their selected rows.
    fn finish_refused_door(&mut self) {
        if matches!(self.mode, Mode::Open | Mode::Close) && self.mission.scenario_world() {
            self.cancel();
        }
    }

    /// The answer of the question. The action runs with "y" or "a", and the
    /// answer is recorded behind it, so a replay gives it again.
    pub(crate) fn theft_key(&mut self, key: char) -> anyhow::Result<()> {
        let Some((held, name)) = self.theft.take() else {
            return Ok(());
        };
        match key {
            'y' => self.mission.world.allow_theft(),
            'a' => self.mission.world.set_thief_mode(ThiefMode::Always)?,
            'v' => self.mission.world.set_thief_mode(ThiefMode::Never)?,
            'n' | '\u{1b}' => {
                self.finish_refused_door();
                return Ok(());
            }
            _ => {
                self.theft = Some((held, name));
                self.repeat_theft_question();
                return Ok(());
            }
        }
        self.theft_answer = Some(key);
        let done = match held {
            Held::Act { key, action } => {
                self.act(key, action);
                Ok(())
            }
            Held::Vehicle { key } => self.vehicle_key(key),
            Held::Item { key } => self.item_key(key),
        };
        self.theft_answer = None;
        done
    }

    /// Say what the witnesses of the last action cried.
    pub(crate) fn tell_theft(&mut self) {
        let reports = self.mission.world.take_theft_reports();
        let Some(first) = reports.first() else {
            return;
        };
        let [name_ko, name] = resident_names(&self.mission.world, &first.witness);
        let (ko, en) = if first.angry {
            (
                format!("{name_ko}: 도둑이다! 공격해 옵니다!"),
                format!("{name}: Thief! You are attacked!"),
            )
        } else {
            (
                format!("{name_ko}: 이봐, 훔치는 걸 다 봤어!"),
                format!("{name}: Hey! I saw you take that!"),
            )
        };
        // Somebody who sees a theft is said before the result of the action.
        // Keep it in `notice`: setting `report` alongside `mission.last`
        // conflicts in checkpoint validation.
        self.notice = Some(Notice::Kept(Message::new(Tone::Warn, &ko, &en)));
    }

    /// The same before an item of a list is taken apart. None holds the key,
    /// else the answer to record behind it.
    pub(crate) fn may_dismantle(&mut self, key: char, id: u64) -> Option<Option<char>> {
        let world = &self.mission.world;
        let loose = world.instance(id).is_some_and(|it| it.position.is_some());
        let Some(owner) = world.foreign_item(id).filter(|_| loose).map(str::to_owned) else {
            return Some(None);
        };
        let answer = self.theft_answer.take();
        match (answer, world.thief_mode()) {
            (Some('v'), _) => Some(answer),
            (Some(_), _) | (None, ThiefMode::Always) => {
                self.mission.world.allow_theft();
                Some(answer)
            }
            (None, ThiefMode::Never) => {
                self.refuse_theft(&owner);
                None
            }
            (None, ThiefMode::Ask) => {
                self.ask_theft(Held::Item { key }, &owner);
                None
            }
        }
    }

    /// Whether the faction question stands before this action. False once the
    /// action was held or refused.
    pub(crate) fn may_take(&mut self, key: char, action: Action) -> bool {
        let world = &self.mission.world;
        let Some(owner) = world.theft_question(action).map(str::to_owned) else {
            return true;
        };
        if self.theft_answer.is_some() {
            return true;
        }
        match world.thief_mode() {
            ThiefMode::Always => true,
            ThiefMode::Never => {
                self.finish_refused_door();
                self.refuse_theft(&owner);
                false
            }
            ThiefMode::Ask => {
                self.ask_theft(Held::Act { key, action }, &owner);
                false
            }
        }
    }
}

#[cfg(test)]
#[path = "theft_tests.rs"]
mod tests;
