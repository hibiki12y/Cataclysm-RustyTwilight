//! `game::cancel_activity_or_ignore_query` and the distractions manager. The
//! wait or work that something disturbs has already stopped when the question
//! comes, so `Yes` needs nothing more and `No` goes on with what is left.

use std::collections::BTreeSet;

use anyhow::{anyhow, bail, ensure, Context, Result};
use crt_core::{
    crafting::ItemWork, gates, Disturbed, HaulRest, PetStashReport, World, MOVES_PER_TURN,
};
use serde::{Deserialize, Serialize};

use super::{
    items::{DropRest, PickupRest},
    panels::{After, Deed, PanelDef, PanelMenu, Step},
    rest::Look,
    transfer::{self, moves::Moves},
    Mode, Session,
};
use crate::{
    client::{Command, Input},
    messages::Message,
    mission::Mission,
    view::{
        panels::{ListPanel, PanelRow},
        transfer::left_behind,
        Language,
    },
};

mod disturbed;
#[cfg(test)]
mod tests;

/// `distraction_type`, in the order in which the manager lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Distraction {
    Noise,
    Pain,
    Attacked,
    HostileFar,
    HostileNear,
    TalkedTo,
    Asthma,
    WeatherChange,
    /// BN's alarm is an alert, independent of the manager's noise switch.
    Alert,
}

use Distraction::*;

impl Distraction {
    const ALL: [Self; 8] = [
        Noise,
        Pain,
        Attacked,
        HostileFar,
        HostileNear,
        TalkedTo,
        Asthma,
        WeatherChange,
    ];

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
            TalkedTo => [
                tr("대화", "Conversation"),
                tr(
                    "누군가 대화를 걸면 작업을 중단합니다.",
                    "Interrupts you if someone starts a conversation.",
                ),
            ],
            Asthma => [
                tr("천식", "Asthma"),
                tr(
                    "천식 발작이 일어나면 작업을 중단합니다.",
                    "Interrupts you if you have an asthma attack.",
                ),
            ],
            WeatherChange => [
                tr("날씨 변화", "Weather change"),
                tr(
                    "날씨가 위험해지면 작업을 중단합니다.",
                    "Interrupts you if the weather becomes dangerous.",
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
    /// A martial arts manual.
    Read,
    /// A spellbook.
    Study,
    StartEngine,
    /// The winch of a garage door.
    Winch,
    /// A resident teaches.
    Lesson,
    /// Work on a part of a vehicle.
    Vehicle,
    Drop,
    PickUp,
    MoveItems,
    /// The queue of a pet's bag in an imported game.
    Stash,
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
            Self::Read => ("읽기", "reading"),
            Self::Study => ("공부", "studying"),
            Self::StartEngine => ("시동걸기", "trying to start the vehicle"),
            Self::Winch => ("윈치 작동시키기", "working the winch"),
            Self::Lesson => ("수련", "training"),
            Self::Vehicle => ("차량과 상호작용하기", "interacting with the vehicle"),
            Self::Drop => ("내려놓기", "dropping"),
            Self::PickUp => ("줍기", "picking up"),
            Self::MoveItems => ("물품 옮기기", "moving items"),
            Self::Stash => world.pet_stash_activity().map(|_| ("숨기기", "stashing"))?,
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
                "cut_up" | "cut_up_all" => ("해체", "salvaging"),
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
    /// The part of a transfer that has not moved, or of a book that is not
    /// read. The world does not keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<Box<Rest>>,
}

/// What an answer brings to its end, or leaves where it is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Rest {
    Moves(Moves),
    Haul(HaulRest),
    /// Lists whose items are separate commands of the record. A replay never
    /// asks about them, so their answers are not recorded either.
    Drops(DropRest),
    Pickup(PickupRest),
    Work(Disturbed),
}

impl Rest {
    /// `open`: no time has passed since the disturbance. Nobody asks about an
    /// older one, and its items may be gone.
    fn valid(&self, task: Task, world: &World, open: bool) -> bool {
        match self {
            Self::Work(rest) => task == Task::of_work(rest) && (!open || world.can_go_on(rest)),
            Self::Moves(moves) => moves.task() == Some(task) && moves.valid(world),
            Self::Haul(rest) => {
                task == Task::MoveItems && (!open || world.hauling()) && rest.valid()
            }
            Self::Drops(rest) => task == Task::Drop && rest.valid(),
            Self::Pickup(rest) => task == Task::PickUp && (!open || rest.valid(world)),
        }
    }

    fn listed(&self) -> bool {
        matches!(self, Self::Drops(_) | Self::Pickup(_))
    }
}

/// What the news of one piece of a list means for the next one.
pub(super) enum Heed {
    Calm,
    /// Something came that the player ignores.
    Ignored,
    Ask(Distraction, Message),
    /// Nothing that BN has a question for.
    Stop,
}

impl Interruption {
    pub(crate) fn valid(&self, world: &World) -> bool {
        let now = world.elapsed_moves();
        let carries = matches!(
            self.task,
            Task::Drop
                | Task::PickUp
                | Task::MoveItems
                | Task::Read
                | Task::Study
                | Task::StartEngine
                | Task::Winch
                | Task::Lesson
                | Task::Vehicle
        );
        let rest = match &self.rest {
            Some(rest) => rest.valid(self.task, world, self.at == now),
            None => !carries,
        };
        let task = match self.task {
            Task::Sleep => self.at == now && self.kind == HostileNear && self.ignored.is_empty(),
            Task::Wait { key, left } => {
                (key.is_ascii_alphanumeric() || key == '#') && (1..=i32::MAX as u32).contains(&left)
            }
            _ => self.kind != Alert,
        };
        self.at <= now && task && rest && self.reason.valid()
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
        match (row, stopped.rest.take().map(|rest| *rest)) {
            (YES | MANAGER, Some(Rest::Moves(moves))) => {
                transfer::moves::stop(game, moves, &stopped.reason);
            }
            (YES | MANAGER, Some(Rest::Haul(rest))) => {
                game.tell(left_behind(rest.count(), Some(&stopped.reason)));
            }
            (YES | MANAGER, Some(Rest::Work(rest))) => game.stop_working(&rest),
            (YES | MANAGER, _) if stopped.task == Task::Stash => {
                game.mission.world.cancel_pet_stash()?;
            }
            (_, rest) => stopped.rest = rest.map(Box::new),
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
            Task::Drop | Task::PickUp | Task::MoveItems => match stopped.rest.map(|rest| *rest) {
                Some(Rest::Moves(moves)) => {
                    return transfer::moves::go_on(game, moves, stopped.ignored);
                }
                Some(Rest::Haul(rest)) => game.haul_on(&rest, stopped.ignored)?,
                _ => bail!("nothing left to move"),
            },
            Task::Read
            | Task::Study
            | Task::StartEngine
            | Task::Winch
            | Task::Lesson
            | Task::Vehicle => match stopped.rest.map(|rest| *rest) {
                Some(Rest::Work(rest)) => game.go_on_working(&rest, stopped.ignored)?,
                _ => bail!("nothing left to do"),
            },
            Task::Stash => {
                let report = game.stash_on(u32::MAX, stopped.ignored)?;
                game.report_stash(report);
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
        // The caller knows that something disturbed a job or a craft (#369).
        let again = || matches!(task, Task::Job | Task::Craft).then(|| Look::seen_again(world));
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
            rest: None,
        });
    }

    /// Whether BN's question comes when something stops a transfer.
    pub(super) fn asks_about_transfers(&self) -> bool {
        self.mission.scenario_world() && self.mission.world.in_wave(gates::WORK_SPOTS)
    }

    pub(super) fn ask_about_rest(
        &mut self,
        (kind, reason): (Distraction, Message),
        task: Task,
        ignored: BTreeSet<Distraction>,
        rest: Rest,
    ) {
        self.scenario_controls.interrupted = Some(Interruption {
            at: self.mission.world.elapsed_moves(),
            task,
            kind,
            ignored,
            reason,
            rest: Some(Box::new(rest)),
        });
    }

    /// Whether a list goes on after one of its pieces. `look` and `start` are
    /// from before that piece.
    pub(super) fn heed(&self, look: &Look, start: u64, ignored: &BTreeSet<Distraction>) -> Heed {
        let world = &self.mission.world;
        let disturbed = world.pickup_interrupted(start);
        let news = look
            .news(world)
            .filter(|_| self.asks_about_transfers())
            .map(|(kind, reason)| {
                let off = &self.scenario_controls.ignored_distractions;
                if off.contains(&kind) || ignored.contains(&kind) {
                    Heed::Ignored
                } else {
                    Heed::Ask(kind, reason)
                }
            });
        match news {
            Some(heed) => heed,
            None if disturbed => Heed::Stop,
            None => Heed::Calm,
        }
    }

    /// Answer the question of a list. Its rest goes on as commands of its own.
    pub(super) fn answer_list(&mut self, row: u64, deed: &Deed) -> Option<Result<Step>> {
        let stopped = open_question(self)?;
        stopped.rest.as_ref().filter(|rest| rest.listed())?;
        if *deed != Deed::Act('.') || !(YES..=IGNORE).contains(&row) {
            return Some(Err(anyhow!("no such answer")));
        }
        let mut stopped = self.scenario_controls.interrupted.take()?;
        let rest = *stopped.rest.take()?;
        if matches!(row, YES | MANAGER) {
            let left = match &rest {
                Rest::Drops(rest) => rest.count(),
                Rest::Pickup(rest) => rest.count(),
                Rest::Moves(_) | Rest::Haul(_) | Rest::Work(_) => return None,
            };
            // An item that was only about to be put on is not left behind.
            let equips = matches!(&rest, Rest::Pickup(rest) if rest.equips());
            if !equips {
                self.observe_message(left_behind(left, Some(&stopped.reason)));
            }
            let after = if row == YES {
                After::Map
            } else {
                After::Distractions
            };
            return Some(Ok(Step::Then(after)));
        }
        if row == IGNORE {
            stopped.ignored.insert(stopped.kind);
        }
        self.cancel();
        let result = match rest {
            Rest::Drops(rest) => self.drop_rest(rest, &stopped.ignored),
            Rest::Pickup(rest) => self.pick_up_rest(rest, &stopped.ignored),
            Rest::Moves(_) | Rest::Haul(_) | Rest::Work(_) => return None,
        };
        Some(result.map(|()| Step::Then(After::Map)))
    }

    /// Ask about the items that the last step did not bring along. `look` is
    /// from before the step.
    pub(super) fn ask_about_haul(&mut self, mut look: Look, ignored: BTreeSet<Distraction>) {
        let off = &self.scenario_controls.ignored_distractions | &ignored;
        loop {
            let world = &mut self.mission.world;
            // Without a name for the reason the report counts what stays.
            let news = look.news(world).or_else(|| Look::seen_again(world));
            let Some((kind, reason)) = news else {
                return;
            };
            let Some(rest) = world.take_haul_rest() else {
                return;
            };
            if !off.contains(&kind) {
                let rest = Rest::Haul(rest);
                self.ask_about_rest((kind, reason), Task::MoveItems, ignored, rest);
                return;
            }
            look = Look::new(world);
            if world.haul_on(&rest).is_err() {
                return;
            }
        }
    }

    fn haul_on(&mut self, rest: &HaulRest, ignored: BTreeSet<Distraction>) -> Result<()> {
        let look = Look::new(&self.mission.world);
        self.mission.world.haul_on(rest)?;
        self.scenario_controls.interrupted = None;
        self.ask_about_haul(look, ignored);
        Ok(())
    }

    /// Put things into the bag of a pet until the queue ends, the turns have
    /// passed or something stops it that the player does not ignore.
    pub(super) fn stash_on(
        &mut self,
        turns: u32,
        ignored: BTreeSet<Distraction>,
    ) -> Result<PetStashReport> {
        let off = &self.scenario_controls.ignored_distractions | &ignored;
        let mut sum = PetStashReport::default();
        loop {
            let look = Look::new(&self.mission.world);
            let report = self.mission.world.continue_pet_stash(turns)?;
            self.scenario_controls.interrupted = None;
            sum = PetStashReport {
                moves: sum.moves + report.moves,
                elapsed_moves: sum.elapsed_moves + report.elapsed_moves,
                stored: sum.stored + report.stored,
                dropped: sum.dropped + report.dropped,
                ..report
            };
            // A single turn is a choice of its own and needs no question.
            if !report.interrupted || turns != u32::MAX {
                return Ok(sum);
            }
            let world = &self.mission.world;
            let news = look.news(world).or_else(|| Look::seen_again(world));
            let Some((kind, reason)) = news else {
                return Ok(sum);
            };
            if !off.contains(&kind) {
                self.scenario_controls.interrupted = Some(Interruption {
                    at: world.elapsed_moves(),
                    task: Task::Stash,
                    kind,
                    ignored,
                    reason,
                    rest: None,
                });
                return Ok(sum);
            }
        }
    }

    /// Go on with paused work until it is done, ten minutes of crafting have
    /// passed or something stops it that the player does not ignore.
    fn go_on_with(&mut self, task: Task, ignored: BTreeSet<Distraction>) -> Result<()> {
        let off = &self.scenario_controls.ignored_distractions | &ignored;
        let began = self.mission.world.elapsed_moves();
        // Keep cumulative craft moves across Ignore/resume stretches (#368).
        let prior_craft = (task == Task::Craft)
            .then(|| self.mission.craft_report())
            .flatten()
            .filter(|r| {
                !r.completed
                    && self
                        .mission
                        .world
                        .current_craft()
                        .is_some_and(|job| job.recipe == r.recipe)
            })
            .map(|r| (r.recipe.clone(), r.moves));
        let mut craft_moves = 0_u32;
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
            if task == Task::Craft {
                let delta = u32::try_from(now.saturating_sub(start)).unwrap_or(u32::MAX);
                craft_moves = craft_moves.saturating_add(delta);
                if let Some((recipe, prior)) = &prior_craft {
                    let cap = (STRETCH as u32).min(u32::try_from(now).unwrap_or(u32::MAX));
                    let total = prior.saturating_add(craft_moves).min(cap);
                    if let Some(report) = self
                        .mission
                        .campaign
                        .as_mut()
                        .and_then(|c| c.craft_report.as_mut())
                        .filter(|r| r.recipe == *recipe)
                    {
                        report.moves = total;
                    }
                }
            }
            let world = &self.mission.world;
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
                    rest: None,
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
            Task::Drop | Task::PickUp | Task::MoveItems | Task::Stash => {
                bail!("a transfer has its own rest")
            }
            Task::Read
            | Task::Study
            | Task::StartEngine
            | Task::Winch
            | Task::Lesson
            | Task::Vehicle => {
                bail!("this work has its own rest")
            }
            Task::Job => return super::homestead::work::proceed(self),
            Task::Craft => {
                let job = self.mission.world.current_craft();
                let job = job.context("nothing to craft")?;
                let (id, batch) = (job.recipe.clone(), job.batch);
                let report = self.mission.craft(&id, batch)?;
                return Ok(!report.completed
                    && report.moves > 0
                    && u64::from(report.moves) < STRETCH
                    && self.mission.world.current_craft().is_some());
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
