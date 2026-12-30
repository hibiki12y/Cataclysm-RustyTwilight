//! `game::cancel_activity_or_ignore_query` and the distractions manager. The
//! wait or work that something disturbs has already stopped when the question
//! comes, so `Yes` needs nothing more and `No` goes on with what is left.

use std::collections::BTreeSet;

use anyhow::{bail, ensure, Context, Result};
use crt_core::{crafting::ItemWork, gates, World, MOVES_PER_TURN};
use serde::{Deserialize, Serialize};

use super::{
    panels::{After, Deed, PanelDef, PanelMenu, Step},
    rest::Look,
    Mode, Session,
};
use crate::{
    client::{Command, Input},
    messages::Message,
    mission::Mission,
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
    /// BN's alarm is an alert, independent of the manager's noise switch.
    Alert,
}

use Distraction::*;

impl Distraction {
    const ALL: [Self; 5] = [Noise, Pain, Attacked, HostileFar, HostileNear];

    /// The name and the explanation of the manager.
    fn words(self, language: Language) -> [&'static str; 2] {
        let tr = |ko, en| language.text(ko, en);
        match self {
            Alert => unreachable!("alerts have no row in the distractions manager"),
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

/// What the answer `No` goes on with. The world itself keeps paused work.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Task {
    /// The choice of the wait menu, and the moves that it still had.
    Wait {
        key: char,
        left: u32,
    },
    /// The world keeps the original deadline and the half-hour retry choice.
    Sleep,
    /// A job of `crt_core::work`.
    Job,
    Craft,
    Build,
    /// Reading, repairing, mending or taking apart one item.
    Item,
}

/// Crafting and building stop after ten minutes for each command.
const STRETCH: u64 = 600 * MOVES_PER_TURN as u64;

impl Task {
    /// The verb of BN's `stop_phrase`, or none if no such work is paused or
    /// BN does it at once.
    fn verb(self, world: &World) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::Wait { .. } => ("대기", "waiting"),
            Self::Sleep => world
                .sleep_danger()
                .then_some(("잠 청하기", "trying to fall asleep"))?,
            Self::Craft => world.current_craft().map(|_| ("제작", "crafting"))?,
            Self::Build => world
                .current_build()
                .map(|_| ("건설하기", "constructing"))?,
            Self::Item => match world.pending_item_work()?.1 {
                ItemWork::Study => ("읽기", "reading"),
                ItemWork::Repair => ("수리", "repairing"),
                ItemWork::Dismantle => ("분해", "disassembly"),
                ItemWork::Maintain(_) => ("고치기", "mending"),
            },
            Self::Job => match world.current_work()?.job.as_str() {
                "clear_rubble" => ("돌 치우기", "clearing that rubble"),
                "chop_tree" => ("벌목", "chopping down a tree"),
                "chop_logs" => ("통나무 자르기", "chopping a log"),
                "chop_planks" => ("널빤지로 가공하기", "cutting planks"),
                "dig_pit" | "dig_channel" => ("땅파기", "digging"),
                "fill_pit" => ("채우기", "filling"),
                "pickaxe" => ("채광", "mining"),
                "jackhammer" => ("구멍 뚫기", "drilling"),
                "burrow" => ("굴 파기", "burrowing"),
                "churn" => ("땅 갈아엎기", "churning earth"),
                "pick_lock" | "pick_lock_bionic" => ("자물쇠 따기", "picking lock"),
                "crack_safe" => ("따기", "cracking"),
                "hack_lock" => ("해킹", "hacking"),
                "pull_nails" => ("못빼기", "prying nails"),
                "hacksaw" => ("금속 절단", "cutting the metal"),
                "bolt_cutters" => ("와이어 절단", "cutting the wire"),
                "cutting_torch" => ("용접", "welding"),
                "hotwire" => ("배선으로 시동 걸기", "hotwiring the vehicle"),
                "mend_vehicle_fault" => ("고치기", "mending"),
                "forage_search" => ("채집", "foraging"),
                "fish" => ("낚시", "fishing"),
                "hand_crank" => ("충전중", "charging"),
                "scan_book" => ("읽을거리 스캔 중", "scanning reading material"),
                "tree_communion" => ("나무와 교감하기", "communing with the trees"),
                "start_fire" => ("불 붙이기", "lighting the fire"),
                "wash_self" => ("씻기", "washing"),
                "shave" => ("깎기", "shaving"),
                "haircut" => ("머리 자르기", "cutting your hair"),
                "meditate" => ("명상", "meditating"),
                "play_game" | "portable_game" => ("놀기", "playing"),
                "sort_loot" => ("물품 정리", "sorting out the loot"),
                "farm_plots" => ("농사", "farming"),
                "tidy_up" => ("정리하기", "tidying up"),
                "build_blueprint" => ("건설하기", "constructing"),
                "butcher_quick" | "butcher_full" => ("도축", "butchering"),
                "field_dress" => ("내장 제거하기", "field dressing"),
                "skin_body" => ("가죽 벗기기", "skinning"),
                "quarter_body" => ("사분할", "quartering"),
                "dismember" => ("해체", "dismembering"),
                "dissect" => ("해부", "dissecting"),
                "bleed" => ("출혈", "bleeding"),
                _ => return None,
            },
        })
    }
}

/// A wait or work that stopped, and what an answer needs to go on with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Interruption {
    /// The question is gone as soon as any other time passes.
    pub at: u64,
    pub task: Task,
    pub kind: Distraction,
    /// What the player ignores until this task ends.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub ignored: BTreeSet<Distraction>,
    pub reason: Message,
}

impl Interruption {
    pub(crate) fn valid(&self, now: u64) -> bool {
        let task = match self.task {
            Task::Sleep => self.at == now && self.kind == HostileNear && self.ignored.is_empty(),
            Task::Wait { key, left } => {
                (key.is_ascii_alphanumeric() || key == '#') && (1..=i32::MAX as u32).contains(&left)
            }
            _ => self.kind != Alert,
        };
        self.at <= now && task && self.reason.valid()
    }

    /// Only a timed choice of the imported rest menu can ask about proximity.
    pub(super) fn timed_danger(&self) -> bool {
        self.kind == HostileNear && matches!(self.task, Task::Wait { key: '1'..='8', .. })
    }
}

fn open_question<'a>(game: &'a Session<'_>) -> Option<&'a Interruption> {
    let stopped = game.scenario_controls.interrupted.as_ref()?;
    let world = &game.mission.world;
    (stopped.at == world.elapsed_moves()
        && !game.mission.phase.finished()
        && stopped.task.verb(world).is_some())
    .then_some(stopped)
}

/// Y, N, M and I answer in either case. Esc and the button beside it are No,
/// as in BN: to close only the list would end the wait without an answer.
pub(crate) fn answering(game: &Session, command: Command) -> Command {
    let asked = game
        .panel()
        .is_some_and(|menu| menu.id == PANEL.id && menu.edit.is_none());
    let row = match command {
        Command::Back {} | Command::Press { key: Input::Esc } => NO,
        // SDL has already translated the physical key before dispatch.
        Command::Press {
            key: Input::Char(key),
        }
        | Command::Key { key } => match key.to_ascii_uppercase() {
            'Y' => YES,
            'N' => NO,
            'M' => MANAGER,
            'I' => IGNORE,
            _ => return command,
        },
        _ => return command,
    };
    if !asked {
        return command;
    }
    Command::Choose {
        panel: PANEL.id.into(),
        row,
        action: '.',
    }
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
        let title = open_question(game).and_then(|stopped| {
            let (ko, en) = stopped.task.verb(&game.mission.world)?;
            let reason = stopped.reason.text(language);
            let ko = format!("{reason} {ko}(을)를 멈춥니까?");
            let en = format!("{reason} Stop {en}?");
            Some(language.text(&ko, &en).to_owned())
        });
        let mut list = ListPanel::new(PANEL.id, title.unwrap_or_default());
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
            if stopped.task == Task::Sleep {
                game.mission.world.stop_trying()?;
            }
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
        match stopped.task {
            Task::Wait { key, left } => game.wait_asking(key, left, stopped.ignored)?,
            Task::Sleep => {
                game.mission
                    .world
                    .continue_past_danger(stopped.ignored.contains(&HostileNear))?;
                game.scenario_controls.interrupted = None;
            }
            task => game.go_on_with(task, stopped.ignored)?,
        }
        Ok(Step::Then(After::Map))
    },
};

/// The numbered wait menu of a BN import can ask about alarms and nearby enemies.
pub(super) fn imported_waits(mission: &Mission) -> bool {
    mission.world.in_wave(gates::WAIT_ASKS)
        && mission
            .compatibility
            .as_ref()
            .is_some_and(|setup| setup.imported.is_some())
}

/// BN's list of what may stop an activity. Enter turns a row on or off.
pub(super) const MANAGER_PANEL: PanelDef = PanelDef {
    id: "distractions",
    key: None,
    label: ("작업 중단 설정 관리자", "Distractions manager"),
    available: |game| {
        let mission = &game.mission;
        (mission.scenario_world() || imported_waits(mission))
            && !mission.phase.finished()
            && mission.calendar().is_some()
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
    /// Leave a question behind if work stopped that was not done. `look` is
    /// from before the work began.
    pub(crate) fn ask_about(&mut self, look: &Look, task: Task) {
        let world = &self.mission.world;
        if !self.mission.scenario_world()
            || !world.in_wave(gates::WORK_ASKS)
            || task.verb(world).is_none()
        {
            return;
        }
        // The caller knows that something disturbed a job.
        let again = || (task == Task::Job).then(|| Look::seen_again(world));
        let Some((kind, reason)) = look.news(world).or_else(|| again().flatten()) else {
            return;
        };
        if self.scenario_controls.ignored_distractions.contains(&kind) {
            // Work that cannot go on has changed nothing and stays paused.
            let _ = self.go_on_with(task, BTreeSet::new());
            return;
        }
        self.scenario_controls.interrupted = Some(Interruption {
            at: world.elapsed_moves(),
            task,
            kind,
            ignored: BTreeSet::new(),
            reason,
        });
    }

    /// Go on with paused work until it is done, ten minutes of crafting have
    /// passed or something stops it that the player does not ignore.
    fn go_on_with(&mut self, task: Task, ignored: BTreeSet<Distraction>) -> Result<()> {
        let off = &self.scenario_controls.ignored_distractions | &ignored;
        let began = self.mission.world.elapsed_moves();
        self.scenario_controls.interrupted = None;
        loop {
            let look = Look::new(&self.mission.world);
            let start = self.mission.world.elapsed_moves();
            let disturbed = match self.stretch(task) {
                Ok(disturbed) => disturbed,
                Err(error) => {
                    // The reason that ends work later is not a refused answer.
                    ensure!(start > began, error);
                    return Ok(());
                }
            };
            let world = &self.mission.world;
            let now = world.elapsed_moves();
            let limited = matches!(task, Task::Craft | Task::Build);
            if world.hp() == 0
                || task.verb(world).is_none()
                || limited && now - began >= STRETCH
                || now == start
            {
                return Ok(());
            }
            let again = || disturbed.then(|| Look::seen_again(world)).flatten();
            let Some((kind, reason)) = look.news(world).or_else(again) else {
                return Ok(());
            };
            if !off.contains(&kind) {
                self.scenario_controls.interrupted = Some(Interruption {
                    at: now,
                    task,
                    kind,
                    ignored,
                    reason,
                });
                return Ok(());
            }
        }
    }

    /// One command's worth of paused work. True if a job was disturbed.
    fn stretch(&mut self, task: Task) -> Result<bool> {
        match task {
            Task::Sleep => bail!("sleep has its own clock"),
            Task::Wait { .. } => bail!("a wait has its own clock"),
            Task::Job => return super::homestead::work::proceed(self),
            Task::Craft => {
                let job = self.mission.world.current_craft();
                let job = job.context("nothing to craft")?;
                let (id, batch) = (job.recipe.clone(), job.batch);
                self.mission.craft(&id, batch)?;
            }
            Task::Build => self.mission.resume_build()?,
            Task::Item => {
                let (id, work, _) = self
                    .mission
                    .world
                    .pending_item_work()
                    .context("no work on an item")?;
                self.mission.item_work(id, work)?;
            }
        }
        Ok(false)
    }

    /// Show the question of what just stopped, also after a save.
    pub(crate) fn ask_interrupted(&mut self) {
        if open_question(self).is_some() {
            let opened = self.open_panel(PANEL.id);
            debug_assert!(opened.is_ok(), "the question is a panel");
        }
    }

    pub(super) fn interrupted(&self) -> bool {
        open_question(self).is_some()
    }

    pub(super) fn leave_interrupt_question(&mut self) {
        if self.mode == Mode::Panel && self.panel.id == PANEL.id {
            self.cancel();
        }
    }
}
