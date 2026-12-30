//! The question of an attempt to sleep, and what the body has to tell.

use anyhow::{bail, ensure, Result};
use crt_core::{Action, BodyNews, Drowse, Wake, MOVES_PER_TURN};

use super::{
    interrupt::{Distraction, Interruption, Task},
    panels::{After, Deed, PanelDef, PanelMenu, Step},
    Mode, Session,
};
use crate::{
    messages::Message,
    view::{
        marks::Tone,
        names::said_languages,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

const ID: &str = "sleep-question";
pub(super) const GET_UP: u64 = 1;
const ASK_AGAIN: u64 = 2;
const ASK_NO_MORE: u64 = 3;
const ANSWERS: [(u64, char); 3] = [(GET_UP, 'S'), (ASK_AGAIN, 'c'), (ASK_NO_MORE, 'C')];

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("잠 청하기", "Trying to sleep"),
    available: |game| {
        game.mission.world.sleep_question()
            && !game.mission.world.sleep_danger()
            && !game.mission.phase.finished()
    },
    open: |_| Step::Free,
    content: |_, _, language| list(language),
    choose,
};

fn list(language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(
        ID,
        tr(
            "잠이 오지 않습니다. 계속 청할까요?",
            "You have trouble sleeping. Keep trying?",
        ),
    );
    list.rows = [
        tr("그만두고 일어납니다", "Get up"),
        tr("계속 잠을 청합니다", "Keep trying"),
        tr(
            "다시 묻지 않고 계속합니다",
            "Keep trying and do not ask again",
        ),
    ]
    .into_iter()
    .zip(ANSWERS)
    .map(|(text, (id, key))| PanelRow::new(id, [key.to_string(), text.to_owned()]))
    .collect();
    list.action('.', tr("고르기", "Choose"));
    list
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    if *deed != Deed::Act('.') && *deed != Deed::Act('a') {
        bail!("no such action");
    }
    let world = &mut game.mission.world;
    ensure!(world.sleep_question(), "no attempt to sleep waits");
    match row {
        GET_UP => world.stop_trying()?,
        ASK_AGAIN => world.keep_trying(true)?,
        ASK_NO_MORE => world.keep_trying(false)?,
        _ => bail!("no such answer"),
    }
    Ok(Step::Changed)
}

/// BN `sleep()`: it asks before the attempt, and then for an alarm.
pub(crate) const BEDTIME: PanelDef = PanelDef {
    id: "sleep",
    key: None,
    label: ("잠자기", "Sleep"),
    available: |game| {
        let world = &game.mission.world;
        // BN asks passengers, but not a driver or a mounted survivor.
        let imported = game.mission.bn_world().is_some()
            && !world.is_riding()
            && world.remote_vehicle().is_none()
            && (world.boarded_vehicle().is_none() || world.passenger_only());
        (game.mission.scenario_world() || imported)
            && !game.mission.phase.finished()
            && world.needs().is_some()
    },
    open: |_| Step::Free,
    content: bedtime,
    choose: go_to_bed,
};

const ALARM: u64 = 2;
/// The same page, after the choice to save the game first.
const ALARM_SAVED: u64 = 3;
/// The rows of the alarm page are the hours, and this one declines it.
const NO_ALARM: u64 = 1;
const YES: u64 = 10;
const NO: u64 = 11;
const SAVE: u64 = 12;
const HOUR: u32 = 3_600 * MOVES_PER_TURN;

/// What BN names before a sleep, because it burns fuel or wakes the sleeper.
fn left_on(game: &Session, language: Language) -> Vec<String> {
    let world = &game.mission.world;
    let data = world.map().catalog();
    let lamp = world
        .light_on()
        .then(|| language.text("켜 둔 등불", "your light").to_owned());
    let bionics = world
        .installed_bionics()
        .filter(|(b, _)| {
            b.upkeep_j > 0
                && world.bionic_active(&b.id)
                && !b.flags.contains("BIONIC_SLEEP_FRIENDLY")
        })
        .map(|(b, _)| language.bionic_name(data, &b.id).to_owned());
    lamp.into_iter().chain(bionics).collect()
}

/// Whether an answer lies down in a game that the player wants saved: this
/// row, or the selected one for Enter. BN `sleep()` calls `quicksave` when it
/// has nothing left to ask.
pub(crate) fn saves_first(game: &Session, row: Option<u64>) -> bool {
    let Some(menu) = game.panel().filter(|menu| menu.id == BEDTIME.id) else {
        return false;
    };
    match (
        menu.pages.last().map(|page| page.key),
        row.or_else(|| crate::view::panels::selected(game)),
    ) {
        (Some(ALARM_SAVED), Some(row)) => matches!(row, NO_ALARM | 3..=9),
        (None, Some(row)) => row == SAVE && !super::alarm::offered(&game.mission.world),
        _ => false,
    }
}

fn bedtime(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let row = |id, key: char, text: &str| PanelRow::new(id, [key.to_string(), text.to_owned()]);
    let alarm = menu
        .pages
        .last()
        .is_some_and(|page| matches!(page.key, ALARM | ALARM_SAVED));
    let mut title = if alarm {
        tr(
            "알람 시계가 있습니다. 알람을 설정합니까?",
            "You have an alarm clock.  Set an alarm?",
        )
    } else {
        tr("정말 주무시겠습니까?", "Are you sure you want to sleep?")
    }
    .to_owned();
    let on = left_on(game, language);
    if !alarm && !on.is_empty() {
        title.push_str(tr(
            " 먼저 끄는 편이 좋습니다: ",
            "  You may want to extinguish or turn off: ",
        ));
        title.push_str(&on.join(", "));
    }
    let mut list = ListPanel::new(BEDTIME.id, title);
    if alarm {
        list.rows.push(row(
            NO_ALARM,
            'N',
            tr(
                "아니오, 알람을 설정하지 않습니다.",
                "No, don't set an alarm.",
            ),
        ));
        for hours in super::alarm::choices(true) {
            let text = if language.korean() {
                format!("{hours}시간 뒤에 깨도록 맞춥니다.")
            } else {
                format!("Set alarm to wake up in {hours} hours.")
            };
            let key = char::from(b'0' + hours);
            list.rows.push(row(u64::from(hours), key, &text));
        }
    } else {
        list.rows.push(row(YES, 'Y', tr("네.", "Yes.")));
        list.rows.push(row(
            SAVE,
            'S',
            tr(
                "네, 그리고 자기 전에 게임을 저장합니다.",
                "Yes, and save game before sleeping.",
            ),
        ));
        list.rows.push(row(NO, 'N', tr("아니.", "No.")));
    }
    list.action('.', tr("선택", "Select"));
    list
}

fn go_to_bed(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    ensure!(*deed == Deed::Act('.'), "no such action");
    let world = &mut game.mission.world;
    let clock = super::alarm::offered(world);
    let hours = match row {
        NO => return Ok(Step::Close),
        YES if clock => return Ok(Step::Page(ALARM)),
        SAVE if clock => return Ok(Step::Page(ALARM_SAVED)),
        YES | SAVE => 24,
        NO_ALARM if clock => 24,
        3..=9 if clock => {
            let hours = u8::try_from(row)?;
            ensure!(!world.is_riding(), "get off the mount first");
            world.set_alarm(hours)?;
            u32::from(hours)
        }
        _ => bail!("no such answer"),
    };
    // BN tries to sleep until one turn past the alarm.
    let past = if hours == 24 { 0 } else { MOVES_PER_TURN };
    game.start_sleep(hours * HOUR + past);
    Ok(Step::Then(After::Map))
}

fn alarm_woke() -> Message {
    Message::new(
        Tone::Good,
        "알람시계가 당신을 일으킵니다.",
        "Your alarm clock wakes you up.",
    )
}

/// A waiting survivor sees the same alarm in the question and the log.
pub(super) fn alarm_rang() -> Message {
    Message::new(Tone::Warn, "알람이 울립니다.", "Your alarm is going off.")
}

/// One line for what happened, the most urgent first.
fn line(news: &BodyNews) -> Option<Message> {
    let warn = |ko, en| Some(Message::new(Tone::Warn, ko, en));
    if let Some(report) = news.woke {
        if let Some(cause) = report.cause {
            return match cause {
                Drowse::Nap => warn("깜빡 졸았습니다.", "You nodded off."),
                Drowse::Exhausted => warn(
                    "더는 버티지 못하고 잠들었습니다.",
                    "You could not stay awake any longer.",
                ),
                Drowse::Collapse => warn(
                    "밀린 잠을 이기지 못하고 쓰러졌습니다.",
                    "You pass out from lack of sleep.",
                ),
            };
        }
        if let Some(ended) = report.ended {
            return match ended {
                Wake::Rested => Some(Message::new(
                    Tone::Good,
                    "편히 잘 쉰 것 같습니다.",
                    "You feel well rested.",
                )),
                Wake::StillInDebt => warn(
                    "몸은 쉬었지만 밀린 잠이 남았습니다.",
                    "Your body is rested, but you still owe sleep.",
                ),
                Wake::TimeUp if report.slept => warn("잠에서 깼습니다.", "Woke up."),
                Wake::TimeUp => warn("끝내 잠들지 못했습니다.", "You could not fall asleep."),
                Wake::Bright => warn("너무 밝아서 깼습니다.", "It is too bright to sleep."),
                Wake::Noise => warn("무언가가 소리를 낸다.", "Something is making noise."),
                Wake::Cold => warn("추워서 깼습니다.", "It is too cold to sleep."),
                Wake::Hot => warn("더워서 깼습니다.", "It is too hot to sleep."),
                Wake::Pain | Wake::Hurt if report.slept => {
                    warn("아파서 깼습니다.", "Pain wakes you.")
                }
                Wake::Pain => warn(
                    "아파서 잠을 청하다 그만뒀습니다.",
                    "You are in pain and stop trying to sleep.",
                ),
                Wake::Hurt => warn(
                    "다쳐서 잠을 청하다 그만뒀습니다.",
                    "You get hurt and stop trying to sleep.",
                ),
                Wake::Danger if report.slept => warn(
                    "다가오는 적을 보고 깼습니다.",
                    "You see an enemy approach and wake.",
                ),
                Wake::Danger => warn(
                    "위험을 느껴 잠을 청하다 그만뒀습니다.",
                    "You sense danger and stop trying to sleep.",
                ),
                Wake::Vomit => warn("속이 뒤집혀 깼습니다.", "Your stomach wakes you."),
                Wake::Alarm if report.slept => Some(alarm_woke()),
                Wake::Alarm => warn(
                    "알람이 울립니다. 한숨도 자지 못했습니다.",
                    "Your alarm goes off and you haven't slept a wink.",
                ),
                Wake::Refused => warn(
                    "약효 때문에 잠들 수 없습니다.",
                    "Something keeps you from sleeping.",
                ),
            };
        }
    }
    match news.rang {
        Some(true) => return Some(alarm_woke()),
        Some(false) => return Some(alarm_rang()),
        None => {}
    }
    if news.slept_through {
        return warn(
            "알람에도 불구하고 도로 잠든 것 같습니다...",
            "It looks like you've slept through the alarm…",
        );
    }
    if news.early {
        return warn(
            "알람이 울리기 전에 일어난 것 같습니다.",
            "It looks like you woke up before your alarm.",
        );
    }
    if let Some(stage) = news.hungry {
        return match stage {
            1 => warn("배가 허전합니다.", "You are eating too little."),
            2 => warn("제대로 먹지 못해 몸이 축납니다.", "You are malnourished."),
            3 => warn("굶어서 뼈만 남았습니다.", "You are emaciated."),
            _ => warn("굶어 죽기 직전입니다.", "You are starving to death."),
        };
    }
    if news.yawned {
        return warn(
            "하품이 납니다. 잠을 자야 합니다.",
            "You yawn. You should get some sleep.",
        );
    }
    if let Some(sign) = news.drowsy {
        return match sign {
            1 => warn("피곤한 듯 눈을 비빕니다.", "You tiredly rub your eyes."),
            2 => warn("작게 하품합니다.", "You let out a small yawn."),
            3 => warn("등을 쭉 폅니다.", "You stretch your back."),
            _ => warn("정신적인 피로감이 느껴집니다.", "You feel mentally tired."),
        };
    }
    None
}

impl Session<'_> {
    /// A scenario's bedtime list and numbered sleep menu start the same
    /// activity. Older maps have no distractions manager.
    pub(super) fn start_sleep(&mut self, moves: u32) {
        let action = if self.mission.scenario_world() {
            let ignore_near = self
                .scenario_controls
                .ignored_distractions
                .contains(&Distraction::HostileNear);
            Action::TrySleep { moves, ignore_near }
        } else {
            Action::Sleep(moves)
        };
        self.mission.apply(action);
    }

    /// The retry letters name rows regardless of the selection. As with
    /// a tap, pick checks whether the filter still shows the named row.
    pub(crate) fn sleep_shortcut(&self, key: char) -> Option<u64> {
        let menu = self.panel()?;
        if menu.id != ID || menu.edit.is_some() || menu.cursor.is_some() {
            return None;
        }
        ANSWERS
            .into_iter()
            .find_map(|(row, letter)| (letter == key).then_some(row))
    }

    pub(super) fn body_news(&mut self) -> Result<()> {
        let world = &mut self.mission.world;
        if self.replay_stops_sleep && world.sleep_danger() {
            world.stop_trying()?;
        }
        if world.sleep_danger() && !self.mission.phase.finished() {
            self.scenario_controls.interrupted = Some(Interruption {
                rest: None,
                at: world.elapsed_moves(),
                task: Task::Sleep,
                kind: Distraction::HostileNear,
                ignored: Default::default(),
                reason: super::rest::close_enemy(world),
            });
        } else if !world.sleep_danger() {
            // Other time ended the attempt, and its warning goes with it.
            let asked = &mut self.scenario_controls.interrupted;
            *asked = asked.take().filter(|stopped| stopped.task != Task::Sleep);
        }
        let news = world.take_body_news();
        if self.mission.phase.finished() {
            return Ok(());
        }
        if let Some(message) = line(&news) {
            self.tell(message);
        }
        if news
            .woke
            .is_some_and(|report| matches!(report.ended, Some(Wake::Rested | Wake::StillInDebt)))
        {
            if let Some(dream) = self.mission.world.last_dream() {
                if dream.at == self.mission.world.elapsed_moves() {
                    let [ko, en] = said_languages().map(|language| language.dream(dream.text));
                    self.tell(Message::new(Tone::Plain, &ko, &en));
                }
            }
        }
        if news.asked && self.mission.world.sleep_question() {
            self.open_panel(ID)?;
        }
        Ok(())
    }

    /// Older saves sometimes show the map while the survivor waits for an
    /// answer. Keep an open menu and its selection on a normal reload.
    pub(crate) fn resume_sleep_question(&mut self) -> Result<()> {
        if self.mode == Mode::Move && (PANEL.available)(self) {
            self.open_panel(ID)?;
        }
        Ok(())
    }

    pub(super) fn leave_sleep_question(&mut self) {
        if self.mode == Mode::Panel && self.panel.id == ID {
            self.cancel();
        }
    }
}
