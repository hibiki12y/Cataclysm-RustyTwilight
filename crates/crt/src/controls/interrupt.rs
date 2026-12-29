//! `game::cancel_activity_or_ignore_query` and the distractions manager. A
//! wait that something disturbs has already stopped when the question comes,
//! so `Yes` needs nothing more and `No` waits for the time that is left.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context};
use serde::{Deserialize, Serialize};

use super::{
    panels::{After, Deed, PanelDef, PanelMenu, Step},
    Mode, Session,
};
use crate::{
    messages::Message,
    view::{
        panels::{ListPanel, PanelRow},
        Language,
    },
};

/// `distraction_type`, in the order in which the manager lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Distraction {
    Noise,
    Pain,
    Attacked,
    HostileFar,
    HostileNear,
}

use Distraction::*;

impl Distraction {
    const ALL: [Self; 5] = [Noise, Pain, Attacked, HostileFar, HostileNear];

    /// The name and the explanation of the manager.
    fn words(self, language: Language) -> [&'static str; 2] {
        let tr = |ko, en| language.text(ko, en);
        match self {
            Noise => [
                tr("소음", "Noise"),
                tr(
                    "소음이 들리면 작업을 중단합니다.",
                    "Interrupts you if you hear a noise.",
                ),
            ],
            Pain => [
                tr("고통", "Pain"),
                tr(
                    "고통이 느껴지면 작업을 중단합니다.",
                    "Interrupts you if you feel pain.",
                ),
            ],
            Attacked => [
                tr("공격받음", "Attacked"),
                tr(
                    "부상당하면 작업을 중단합니다.",
                    "Interrupts you if you are hurt.",
                ),
            ],
            HostileFar => [
                tr("적대적 개체 확인됨", "Hostile Spotted"),
                tr(
                    "적이 시야에 들어오면 작업을 중단합니다.",
                    "Interrupts you if you see an enemy.",
                ),
            ],
            HostileNear => [
                tr("적대적 개체 접근", "Hostile Dangerously Close"),
                tr(
                    "적이 5칸 이내로 접근하면 작업을 중단합니다.",
                    "Interrupts you if an enemy comes within 5 squares.",
                ),
            ],
        }
    }
}

/// A wait that stopped, and what an answer needs to go on with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Interruption {
    /// The question is gone as soon as any other time passes.
    pub at: u64,
    /// The choice of the wait menu, and the moves that it still had.
    pub key: char,
    pub left: u32,
    pub kind: Distraction,
    /// What the player ignores until this wait ends.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ignored: BTreeSet<Distraction>,
    pub reason: Message,
}

impl Interruption {
    pub(crate) fn valid(&self, now: u64) -> bool {
        self.at <= now
            && (self.key.is_ascii_alphanumeric() || self.key == '#')
            && (1..=i32::MAX as u32).contains(&self.left)
            && self.reason.valid()
    }
}

fn open_question<'a>(game: &'a Session<'_>) -> Option<&'a Interruption> {
    let stopped = game.scenario_controls.interrupted.as_ref()?;
    (stopped.at == game.mission.world.elapsed_moves() && !game.mission.phase.finished())
        .then_some(stopped)
}

const YES: u64 = 1;
const NO: u64 = 2;
const MANAGER: u64 = 3;
const IGNORE: u64 = 4;

pub(super) const PANEL: PanelDef = PanelDef {
    id: "interrupted",
    key: None,
    label: ("작업 중단", "Interrupted"),
    available: |game| open_question(game).is_some(),
    open: |_| Step::Free,
    content: |game, _, language| {
        let tr = |ko, en| language.text(ko, en);
        let reason = open_question(game).map_or("", |stopped| stopped.reason.text(language));
        let mut list = ListPanel::new(
            PANEL.id,
            format!("{reason} {}", tr("대기(을)를 멈춥니까?", "Stop waiting?")),
        );
        list.rows = [
            (YES, "Y", tr("예", "Yes")),
            (NO, "N", tr("아니오", "No")),
            (MANAGER, "M", tr("관리자 창 열기", "Open manager")),
            (
                IGNORE,
                "I",
                tr(
                    "작업 완료시까지 다른 방해 무시",
                    "Ignore further distractions and finish",
                ),
            ),
        ]
        .map(|(id, key, text)| PanelRow::new(id, [key, text]))
        .into();
        list.action('.', tr("선택", "Select"));
        list
    },
    choose: |game, row, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        let mut stopped = open_question(game).context("nothing was stopped")?.clone();
        if matches!(row, YES | MANAGER) {
            // An answered question must not come back from a save.
            game.scenario_controls.interrupted = None;
        }
        match row {
            YES => return Ok(Step::Then(After::Map)),
            MANAGER => return Ok(Step::Then(After::Distractions)),
            NO => {}
            IGNORE => {
                stopped.ignored.insert(stopped.kind);
            }
            _ => bail!("no such answer"),
        }
        game.wait_asking(stopped.key, stopped.left, stopped.ignored)?;
        Ok(Step::Then(After::Map))
    },
};

/// BN's list of what may stop an activity. Enter turns a row on or off.
pub(super) const MANAGER_PANEL: PanelDef = PanelDef {
    id: "distractions",
    key: None,
    label: ("작업 중단 설정 관리자", "Distractions manager"),
    available: |game| {
        let mission = &game.mission;
        mission.scenario_world() && !mission.phase.finished() && mission.calendar().is_some()
    },
    open: |_| Step::Free,
    content: manager,
    choose: |game, row, deed| {
        ensure!(*deed == Deed::Act('.'), "no such action");
        let at = usize::try_from(row).ok().and_then(|row| row.checked_sub(1));
        let kind = at.and_then(|at| Distraction::ALL.get(at));
        let kind = *kind.context("no such distraction")?;
        let off = &mut game.scenario_controls.ignored_distractions;
        if !off.remove(&kind) {
            off.insert(kind);
        }
        Ok(Step::Changed)
    },
};

fn manager(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(
        MANAGER_PANEL.id,
        tr("작업 중단 설정 관리자", "Distractions manager"),
    );
    let off = &game.scenario_controls.ignored_distractions;
    list.rows = (1..)
        .zip(Distraction::ALL)
        .map(|(id, kind)| {
            let [name, help] = kind.words(language);
            let state = if off.contains(&kind) {
                tr("사용 안함", "Disabled")
            } else {
                tr("설정됨", "Enabled")
            };
            let mut row = PanelRow::new(id, [name, state]);
            row.detail = help.into();
            row
        })
        .collect();
    list.action('.', tr("전환", "Toggle"));
    list
}

impl Session<'_> {
    /// Show the question of the wait that just stopped, also after a save.
    pub(crate) fn ask_interrupted(&mut self) {
        if open_question(self).is_some() {
            let opened = self.open_panel(PANEL.id);
            debug_assert!(opened.is_ok(), "the question of a wait is a panel");
        }
    }

    pub(super) fn leave_interrupt_question(&mut self) {
        if self.mode == Mode::Panel && self.panel.id == PANEL.id {
            self.cancel();
        }
    }
}
