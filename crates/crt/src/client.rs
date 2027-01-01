//! Everything a front end may ask of a running game. A front end sends a
//! [`Command`] and shows what [`apply`] left behind. No terminal or SDL types.

mod edit;
pub(crate) mod keys;
mod look;
pub(crate) mod pointer;
#[cfg(test)]
mod restart_tests;
pub(crate) mod slots;
pub(crate) mod sounds;
pub(crate) mod status;
pub(crate) mod tutorial;
pub(crate) mod walk;

use std::{fmt, time::Instant};

use crt_core::Point;
use serde::{Deserialize, Serialize};

use crate::{
    controls::{
        panels::{Gone, Said},
        Mode, Notice, Session,
    },
    view::{screen::scrollable, Language, View, MIN_COLS, MIN_ROWS},
};
use pointer::Act;
use slots::{Action, Slots, Storage};
use walk::Walk;

/// A row and its command must agree after a browser reads and sends them.
/// Keep every existing numeric input, including those from native clients.
pub(crate) mod row_id {
    use serde::{Deserialize, Deserializer, Serializer};

    const FIRST_UNSAFE: u64 = 1 << 53;

    pub(crate) fn serialize<S: Serializer>(id: &u64, out: S) -> Result<S::Ok, S::Error> {
        if *id < FIRST_UNSAFE {
            out.serialize_u64(*id)
        } else {
            out.collect_str(id)
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(input: D) -> Result<u64, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Id {
            Number(u64),
            Decimal(String),
        }
        match Id::deserialize(input)? {
            Id::Number(id) => Ok(id),
            Id::Decimal(text) => text
                .parse::<u64>()
                .ok()
                .filter(|&id| id >= FIRST_UNSAFE && id.to_string() == text)
                .ok_or_else(|| serde::de::Error::custom("invalid large row id")),
        }
    }
}

/// One request of the player who owns this game. Watchers never send one.
/// Variants without data are `Save {}`: serde accepts unknown fields on a
/// unit variant even with `deny_unknown_fields`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    /// Physical key. [`keys::translate`] gives it a meaning in the current state.
    Press {
        key: Input,
    },
    /// Composed or pasted text. Refused unless a text field is open and the
    /// whole text fits.
    Text {
        text: String,
    },
    /// Submit an HTML editor once. Check the displayed field and its old
    /// value before replacing the draft or applying its Enter action.
    SubmitEdit {
        editor: String,
        previous: String,
        text: String,
    },
    /// Exact session key. Key 'p' is Persuade as in older replays,
    /// Press 'p' is Save. Outside text input 'r' is refused.
    Key {
        key: char,
    },
    /// Leave the current screen first, then Key. Never accepts 'r'.
    Open {
        key: char,
    },
    /// A note is pinned to one absolute overmap tile and floor.
    MapNote {
        at: [i32; 3],
        action: crate::map_notes::NoteAction,
    },
    /// Free cursor moves in a list, down for positive numbers.
    Scroll {
        rows: i32,
    },
    /// Own coordinates: `crt_core::Point` accepts unknown fields.
    Click {
        x: u16,
        y: u16,
        button: Button,
    },
    /// A scenario click belongs to the map and input mode that were on
    /// screen. Two delayed right clicks must not turn targeting into fire.
    MapClick {
        origin: [i32; 3],
        at: [u16; 2],
        action: u64,
        mode: Mode,
        button: Button,
        travel: bool,
    },
    /// Open LOOK on the square at the center of the displayed camera.
    StartLook {
        origin: [i32; 3],
        at: [u16; 2],
        action: u64,
    },
    /// The free LOOK pointer and its key belong to the same displayed window.
    LookAt {
        origin: [i32; 3],
        at: [u16; 2],
        key: char,
    },
    /// A route or cursor in the displayed web window. Never accepted
    /// directly from the wire or exposed as a replay command.
    #[serde(skip)]
    WindowClick {
        at: Point,
    },
    /// A right click one step across the current web map boundary.
    /// The server derives the direction from the displayed square.
    #[serde(skip)]
    WindowAdjacent {
        direction: crt_core::Direction,
    },
    /// Start or stop the previewed route.
    Walk {},
    /// Take one step of a started route. The front end owns the timer.
    Stride {},
    /// The same, sent before the reply to the stride in front of it. If that
    /// one ended the route or opened a question, this one does nothing.
    StrideAhead {},
    /// Forget a local route or ask to stop an overmap walk.
    Stop {},
    /// Only an answer to the current stop question can end the trip.
    AnswerStop {
        serial: u32,
        yes: bool,
    },
    /// Esc: leave a prompt or a screen. On the map it asks for the main menu.
    Back {},
    /// Ask whether to restart. Sent again, it cancels like any other command.
    Restart {},
    /// Answer the open question. Only a yes to it restarts the game.
    Answer {
        yes: bool,
    },
    /// Select a save slot from zero, or leave the slot screen with None.
    Slot {
        index: Option<u8>,
    },
    /// Write the selected slot, or the active one when none is selected.
    Save {},
    /// Write the active slot and end the game. After an error it goes on.
    SaveQuit {},
    /// Read the selected slot.
    Load {},
    Quit {},
    /// Named BN action on the live scenario map. A multi-step action opens
    /// its own selector, so a delayed key never acts on an unrelated menu.
    Action {
        id: String,
    },
    /// Open a registered list by its id. This is free and not recorded.
    Panel {
        id: String,
    },
    /// Act on a row of the open list. Rows have physical or stored ids, so a
    /// late choice can never reach another row. The action ' ' only moves
    /// the cursor to the row, and row 0 stands for the whole list.
    Choose {
        panel: String,
        #[serde(with = "row_id")]
        row: u64,
        action: char,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Input {
    Char(char),
    Up,
    Down,
    Left,
    Right,
    Enter,
    Esc,
    Backspace,
    PageUp,
    PageDown,
    Home,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Button {
    Primary,
    Secondary,
}

/// A live trigger press is valid only for the resident and square shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Attack {
    pub key: char,
    pub resident: u32,
    pub target: Point,
}

/// What the player is asked before a command that cannot be undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Question {
    Restart,
    /// BN asks before a step into danger. The key takes the step.
    Step(#[serde(skip)] char),
    /// Ask before attacking a non-hostile resident, never during replay.
    Attack(#[serde(skip)] Attack),
    /// Ask before a plane in the air loses its pilot.
    LetGo(#[serde(skip)] char),
    /// `V` in the recipe list marks all new recipes at once.
    ReadRecipes,
    /// The item list asks before a harmful meal and before it drops clothes
    /// that fit nowhere. The list keeps this question itself.
    Meal,
}

#[must_use]
#[derive(Debug)]
pub(crate) enum Reply {
    /// The session, the slot choice or the route may have changed.
    Done,
    /// As [`Reply::Done`], but the autosave that was due has failed.
    Unsaved,
    /// The input means nothing here. A front end may use it itself.
    Ignored,
    /// The chosen slot is about to be overwritten or read. The same command
    /// again confirms.
    Confirm,
    /// Nothing was recorded for the refused part, and a route has ended. A
    /// refused text leaves its field as it was.
    // The terminal reads the frame alone, so only SDL and the tests open it.
    Refused(Refusal),
    /// The front end opens its main menu. The game has not changed.
    Menu,
    Quit,
}

/// Only `kind` may leave the process. `detail` can hold a file path, so
/// neither the JSON nor the message of a refusal contains it.
#[derive(Debug, Serialize)]
pub(crate) struct Refusal {
    pub kind: Refused,
    #[serde(skip)]
    pub detail: anyhow::Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Refused {
    NotNow,
    Unreachable,
    WalkStopped,
    Slot,
    Text,
    /// The list is closed or not available, or the row is no longer in it.
    Gone,
    /// The survivor tried to grab something or change floors on the map.
    NothingToGrab,
    /// The same in a game where only vehicles can be grabbed.
    NoVehicleToGrab,
    NoWayDown,
    NoWayUp,
    /// Read-only spectator connection attempted to send a mutating command.
    ReadOnly,
}

impl Refused {
    fn with(self, detail: impl Into<anyhow::Error>) -> Refusal {
        Refusal {
            kind: self,
            detail: detail.into(),
        }
    }

    /// An error of the session as a refusal.
    fn session(error: anyhow::Error) -> Refusal {
        let kind = if let Some(&kind) = error.downcast_ref::<Self>() {
            kind
        } else if error.is::<Gone>() {
            Self::Gone
        } else {
            Self::NotNow
        };
        kind.with(error)
    }

    fn because(self, detail: &'static str) -> Refusal {
        self.with(anyhow::Error::msg(detail))
    }
}

/// A session can attach a player-facing code without losing the local cause.
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "refused: {self:?}")
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(&self.kind, f)
    }
}

/// The local cause stays reachable for a log on this computer.
impl std::error::Error for Refusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.detail.as_ref())
    }
}

/// What a front end keeps beside the session. Borrowed, so that a client
/// with more state of its own keeps these fields where they are.
pub(crate) struct Desk<'d, 'a, 'b> {
    pub slots: &'d mut Slots,
    pub walk: &'d mut Option<Walk>,
    pub storage: &'d mut Storage<'a, 'b>,
}

/// Zone, position and cursor for a camera that follows the survivor.
#[cfg(feature = "graphics")]
pub(crate) struct Place {
    pub zone: String,
    pub player: Point,
    pub focus: Option<Point>,
}

/// The ids of the mods that a game was started with, in their load order.
pub(crate) fn world_mods<'a>(game: &'a Session) -> Vec<&'a str> {
    game.mission
        .world
        .map()
        .catalog()
        .mods()
        .iter()
        .map(|info| info.id.as_str())
        .collect()
}

#[cfg(feature = "graphics")]
pub(crate) fn place(game: &Session) -> Place {
    let world = &game.mission.world;
    Place {
        zone: world.active_zone().to_owned(),
        player: world.player(),
        focus: game
            .map_cursor()
            .map(|cursor| cursor.at)
            .or(game.aim.map(|aim| aim.target)),
    }
}

/// No list needs more rows at once. The limit keeps one command short.
const SCROLL_LIMIT: u32 = 1024;

/// An open question covers the game. Files and the end of the game do not
/// belong to it, so these commands only close the question on their way.
/// Everything else is an answer, and what is not a clear yes is a no.
fn answering(cmd: Command) -> Command {
    match cmd {
        Command::Answer { .. }
        | Command::Slot { .. }
        | Command::Save {}
        | Command::SaveQuit {}
        | Command::Load {}
        | Command::Quit {} => cmd,
        Command::Press { key } => keys::answer(Some(key)),
        _ => keys::answer(None),
    }
}

/// The item list takes the answer to its own question as a key. Enter gives the
/// `chosen` answer, which is No until an arrow moves to Yes. The keys that open
/// the question or act on the list behind it say No.
fn meal_answer(cmd: Command, chosen: bool) -> Command {
    let yes = match cmd {
        Command::Answer { yes } => yes,
        Command::Press {
            key: Input::Char('y' | 'Y'),
        } => true,
        Command::Press { key: Input::Enter } => chosen,
        Command::Press {
            key: Input::Char(' ' | '.'),
        } => false,
        _ => return cmd,
    };
    Command::Key {
        key: if yes { '.' } else { 'l' },
    }
}

/// The only function through which a front end changes a session.
pub(crate) fn apply<'a>(cmd: Command, game: &mut Session<'a>, desk: Desk<'_, 'a, '_>) -> Reply {
    if game.course.is_some() {
        tutorial::apply(cmd, game, desk)
    } else {
        dispatch(cmd, game, desk)
    }
}

fn dispatch<'a>(cmd: Command, game: &mut Session<'a>, desk: Desk<'_, 'a, '_>) -> Reply {
    // While the owner's travel question is visible, a click or held key
    // from the previous view cannot select another destination.
    if game.map_travel.confirm
        && !matches!(
            cmd,
            Command::Quit {}
                | Command::MapNote {
                    action: crate::map_notes::NoteAction::TravelAnswer { .. },
                    ..
                }
        )
    {
        if matches!(cmd, Command::Back {} | Command::Press { key: Input::Esc }) {
            game.map_travel.dismiss();
            return Reply::Done;
        }
        return Reply::Ignored;
    }
    if let Some(reply) = Walk::interrupt_chart(desk.walk, game, &cmd) {
        return reply;
    }
    let cmd = match cmd {
        // A late answer must not dismiss an unrelated question or walk.
        Command::AnswerStop { .. } => return Reply::Ignored,
        // Only the web window can resolve a scoped map coordinate.
        Command::MapClick { .. } => return Reply::Ignored,
        Command::StrideAhead {}
            if game.mode == Mode::Move
                && game.question.is_none()
                && desk.slots.selected.is_none()
                && desk.walk.as_ref().is_some_and(|walk| walk.due.is_some()) =>
        {
            Command::Stride {}
        }
        Command::StrideAhead {} => return Reply::Ignored,
        // A delayed list shortcut cannot answer a modal or interrupt a route
        // that already took the player out of the list.
        Command::Choose { ref panel, .. }
            if (panel == crate::controls::INSPECTION.id
                || panel == crate::controls::console::PANEL.id
                    && game.mission.scenario_world()
                || panel == crate::controls::look::LIST_ITEMS.id)
                && (desk.slots.selected.is_some()
                    || game.question.is_some()
                    || !game.panel().is_some_and(|menu| menu.id == *panel)) =>
        {
            return Reply::Ignored;
        }
        // A delayed menu shortcut must not discard a companion's pending
        // order or bypass the cost that is paid on leaving the armor menu.
        Command::Open { .. } | Command::Panel { .. }
            if game
                .panel()
                .is_some_and(|menu| menu.companion_armor.is_some()) =>
        {
            return Reply::Ignored;
        }
        Command::SubmitEdit { .. } if desk.slots.selected.is_some() || game.question.is_some() => {
            return Reply::Ignored;
        }
        Command::StartLook {
            origin,
            at: [x, y],
            action,
        } if desk.slots.selected.is_some()
            || !look::can_start(game, origin, Point { x, y }, action) =>
        {
            return Reply::Ignored;
        }
        Command::LookAt {
            origin,
            at: [x, y],
            key,
        } => {
            if desk.slots.selected.is_some() || game.question.is_some() {
                return Reply::Ignored;
            }
            let Some(command) = look::resolve(game, origin, Point { x, y }, key) else {
                return Reply::Ignored;
            };
            command
        }
        other => other,
    };
    let cmd = if game.question.is_some() {
        answering(cmd)
    } else if game.menu.confirm_meal && game.mode.item_list() {
        // BN `query_popup::query_once`: LEFT and RIGHT go round the two answers.
        if let Command::Press {
            key: Input::Left | Input::Right | Input::Char('h' | 'l' | '4' | '6'),
        } = cmd
        {
            game.menu.chose_yes ^= true;
            return Reply::Done;
        }
        meal_answer(cmd, game.menu.chose_yes)
    } else {
        let cmd = crate::controls::interrupt::answering(game, cmd);
        crate::view::panels::answering(game, cmd)
    };
    let act = match cmd {
        Command::Press { key } => if desk.slots.selected.is_some() {
            desk.slots.press(key)
        } else if Walk::shown(desk.walk.as_ref()).is_some()
            && matches!(key, Input::Enter | Input::Char(' '))
        {
            Some(Command::Walk {})
        } else {
            keys::translate(key, game).map(|cmd| keys::interrupt(game, cmd))
        }
        .map(Act::Command),
        // The slot screen covers the map.
        Command::Click { .. } | Command::WindowClick { .. } | Command::WindowAdjacent { .. }
            if desk.slots.selected.is_some() =>
        {
            None
        }
        Command::WindowAdjacent { direction } => {
            pointer::secondary_edge(game, Walk::shown(desk.walk.as_ref()), direction)
        }
        Command::WindowClick { .. } if game.look_cursor().is_some() => Some(Act::Command(cmd)),
        Command::WindowClick { at } => {
            let local = crate::view::scene::MapWindow::for_mission(&game.mission)
                .and_then(|window| window.local(at, &game.mission));
            let confirm = Walk::shown(desk.walk.as_ref()).is_some_and(|walk| {
                local.map_or_else(
                    || walk.window.is_some() && walk.target == at,
                    |p| walk.targets_local(p),
                )
            });
            Some(if confirm {
                Act::Command(Command::Walk {})
            } else {
                Act::Preview {
                    at: local.unwrap_or(at),
                    window: local.is_none(),
                }
            })
        }
        Command::Click { x, y, button } => pointer::click(
            game,
            Walk::shown(desk.walk.as_ref()),
            Point { x, y },
            button,
        ),
        cmd => Some(Act::Command(cmd)),
    };
    let Some(act) = act else {
        return Reply::Ignored;
    };
    // A failed save writes its notice anew each time.
    let save = matches!(act, Act::Command(Command::Save {} | Command::SaveQuit {}));
    // A panel keeps the words about a rejected entry on a repeated submit.
    let submit = matches!(
        act,
        Act::Command(Command::Key { key: '\n' } | Command::SubmitEdit { .. })
    ) && game.editing();
    let before = game.notice.clone().filter(|_| !save);
    let unanswered = game.refused.take();
    // Only a refusal from this command may leave a reason under a menu.
    let blocked = game.blocked_flags().map(std::mem::take);
    let Desk {
        slots,
        walk,
        storage,
    } = desk;
    let trip = match &act {
        Act::Command(cmd) => Walk::put_aside(walk, game, cmd),
        _ => None,
    };
    let desk = Desk {
        slots,
        walk: &mut *walk,
        storage,
    };
    let result = run(act, game, desk);
    if let Some(trip) = trip {
        *walk = trip.take_up(game);
    }
    match result {
        Ok(reply) => {
            if matches!(reply, Reply::Quit | Reply::Confirm) {
                for (flag, was) in game.blocked_flags().into_iter().zip(blocked) {
                    *flag = was;
                }
            }
            if matches!(reply, Reply::Quit) {
                game.refused = unanswered;
            }
            if game.mode == Mode::Move {
                game.ask_interrupted();
            }
            game.remember_lore();
            reply
        }
        Err(refusal) => {
            answer_refusal(game, before, submit, refusal.kind);
            // An error with words for the player is the answer, on any page.
            if let Some(Said(words)) = refusal.detail.downcast_ref() {
                game.notice = Some(Notice::Kept(words.clone()));
                game.refused = Some(None);
            }
            Reply::Refused(refusal)
        }
    }
}

/// Run [`apply`] for a graphical front end that renders [`Reply::Refused`]
/// in its own status line, clearing the terminal refusal flag inside `client`.
#[cfg(feature = "graphics")]
pub(crate) fn apply_window<'a>(
    cmd: Command,
    game: &mut Session<'a>,
    desk: Desk<'_, 'a, '_>,
) -> Reply {
    let reply = apply(cmd, game, desk);
    game.refused = None;
    reply
}

/// Let the screens say that the last command was refused. An older message must
/// not read like its answer. A repeated rejected edit keeps the words about it.
fn answer_refusal(game: &mut Session, before: Option<Notice>, submit: bool, kind: Refused) {
    let keep = submit && matches!(game.notice, Some(Notice::Kept(_)));
    if game.notice == before && !keep {
        game.notice = None;
    }
    // A notice of this command or a reason inside the panel is the answer.
    let said = game.notice.is_some() || panel_says_why(game);
    game.refused = Some((!said).then_some(kind));
}

/// Whether the open panel draws a reason for this refusal. The picture without
/// its reasons then differs. Panels set their flags also where they draw none.
fn panel_says_why(game: &mut Session) -> bool {
    if !matches!(
        game.mode,
        Mode::Tactics
            | Mode::Community
            | Mode::Homestead
            | Mode::Vehicle
            | Mode::Powers
            | Mode::Mobility
    ) || !game.blocked_flags().into_iter().any(|flag| *flag)
    {
        return false;
    }
    let draw = |game: &Session| {
        let view = View {
            language: Language::default(),
            color: false,
        };
        view.frame(game, MIN_COLS, MIN_ROWS)
    };
    let shown = draw(game);
    let flags = game.blocked_flags().map(std::mem::take);
    let quiet = draw(game);
    for (flag, was) in game.blocked_flags().into_iter().zip(flags) {
        *flag = was;
    }
    shown != quiet
}

/// A successful key is also the moment at which an autosave can be due.
/// False reports that it failed.
fn press_key<'a>(
    key: char,
    game: &mut Session<'a>,
    storage: &mut Storage<'a, '_>,
) -> Result<bool, Refusal> {
    game.key(key).map_err(Refused::session)?;
    Ok(autosaved(game, storage))
}

/// "Yes, and save game before sleeping." A game that could not be saved does
/// not go to sleep.
fn save_before_sleep<'a>(
    row: Option<u64>,
    slots: &mut slots::Slots,
    game: &mut Session<'a>,
    storage: &mut Storage<'a, '_>,
) -> Result<(), Refusal> {
    if !crate::controls::sleep::saves_first(game, row) {
        return Ok(());
    }
    slots.select(None);
    slots
        .apply(Action::Write, game, storage)
        .map(drop)
        .map_err(|error| {
            game.notice = Some(Notice::SaveFailed);
            Refused::Slot.with(error)
        })
}

fn autosaved<'a>(game: &mut Session<'a>, storage: &mut Storage<'a, '_>) -> bool {
    let saved = storage.autosave.after_input(game).is_ok();
    if !saved {
        game.notice = Some(Notice::SaveFailed);
    }
    saved
}

fn run<'a>(act: Act, game: &mut Session<'a>, desk: Desk<'_, 'a, '_>) -> Result<Reply, Refusal> {
    let Desk {
        slots,
        walk,
        storage,
    } = desk;
    // Every other request ends a route. Back does nothing more than that.
    if !matches!(act, Act::Command(Command::Walk {} | Command::Stride {}))
        && walk.take().is_some()
        && matches!(act, Act::Command(Command::Back {}))
    {
        return Ok(Reply::Done);
    }
    let question = game.question.take();
    // Only the same command again may confirm an overwrite.
    if !matches!(act, Act::Command(Command::Save {} | Command::Load {})) {
        slots.pending = None;
    }
    let cmd = match act {
        Act::Command(cmd) => cmd,
        Act::Preview { at, window } => {
            *walk = if window {
                Walk::plan_window(game, at)
            } else {
                Walk::plan(game, at)
            };
            return if walk.is_some() {
                Ok(Reply::Done)
            } else {
                Err(Refused::Unreachable.because("no known route to this square"))
            };
        }
        // Aiming and inspecting spend no time, so no autosave can be due.
        Act::Aim(target) => {
            pointer::aim(game, target).map_err(|e| Refused::NotNow.with(e))?;
            return Ok(Reply::Done);
        }
        Act::NoRangedWeapon => {
            game.observe_message(crate::messages::Message::new(
                crate::view::marks::Tone::Info,
                "원거리 무기를 휘두를 수 없습니다.",
                "You are not wielding a ranged weapon.",
            ));
            return Ok(Reply::Done);
        }
        // `try_get_right_click_action` on a square without a use.
        Act::NothingHere => {
            game.observe_message(crate::messages::Message::new(
                crate::view::marks::Tone::Plain,
                "딱히 눈에 띄는 것이 없습니다.",
                "Nothing relevant here.",
            ));
            return Ok(Reply::Done);
        }
        Act::OutOfRange => {
            game.observe_message(crate::messages::Message::new(
                crate::view::marks::Tone::Plain,
                "사거리 안의 다른 칸을 고르세요.",
                "Choose another square in range.",
            ));
            return Ok(Reply::Done);
        }
        Act::Inspect(key, id) => {
            pointer::inspect(game, key, id).map_err(|e| Refused::NotNow.with(e))?;
            return Ok(Reply::Done);
        }
        Act::Adjacent { action, key } => {
            game.scenario_action(action).map_err(Refused::session)?;
            // A refusal such as a retracted shell leaves the player in
            // movement mode. Never interpret the direction as a step.
            if !game.choosing_adjacent() && game.mode != Mode::Close {
                return Ok(Reply::Done);
            }
            let saved = press_key(key, game, storage);
            if saved.is_err() {
                game.cancel();
            }
            return Ok(if saved? { Reply::Done } else { Reply::Unsaved });
        }
    };
    let editing = game.editing();
    let mut saved = true;
    match cmd {
        Command::Press { .. }
        | Command::Click { .. }
        | Command::MapClick { .. }
        | Command::LookAt { .. }
        | Command::StrideAhead {}
        | Command::AnswerStop { .. }
        | Command::WindowAdjacent { .. } => {
            unreachable!("resolved by apply")
        }
        Command::StartLook { at: [x, y], .. } => {
            game.open_panel("look").map_err(Refused::session)?;
            game.move_look_cursor(Point { x, y })
                .map_err(Refused::session)?;
        }
        Command::WindowClick { at } => game.move_look_cursor(at).map_err(Refused::session)?,
        Command::Text { text } => {
            if !editing {
                return Err(Refused::NotNow.because("no text field is open"));
            }
            if text.chars().any(char::is_control) {
                return Err(Refused::Text.because("text contains a control character"));
            }
            game.type_text(&text).map_err(|e| Refused::Text.with(e))?;
            saved = autosaved(game, storage);
        }
        Command::SubmitEdit {
            editor,
            previous,
            text,
        } => {
            if !editing {
                return Err(Refused::NotNow.because("no active text field"));
            }
            edit::replace(game, &editor, &previous, &text).map_err(|e| Refused::Text.with(e))?;
            saved = press_key('\n', game, storage)?;
        }
        Command::MapNote { at, action } => {
            if slots.selected.is_some() {
                return Err(Refused::NotNow.because("close the save slots first"));
            }
            let transient = action.is_search() || action.is_travel();
            let before = game.action_number();
            *walk = game.map_note_action(at, action).map_err(Refused::session)?;
            // Confirming a walk can commit a change of movement mode.
            // Leave a preview, a declined question or a search unsaved.
            if !transient || game.action_number() != before {
                saved = autosaved(game, storage);
            }
        }
        // 'r' passes every menu and reaches the restart. Open always
        // closes a text field first, so there it is never a letter.
        Command::Key { key: 'r' | 'R' } if !editing => {
            return Err(Refused::NotNow.because("restart has its own command"));
        }
        Command::Open { key: 'r' | 'R' } => {
            return Err(Refused::NotNow.because("restart has its own command"));
        }
        // Keep uppercase T distinct from the nearby list's internal next-tab key.
        Command::Key { key: 'T' }
            if !editing
                && game
                    .panel()
                    .is_some_and(|menu| menu.id == crate::controls::look::LIST_ITEMS.id) =>
        {
            if slots.selected.is_some() {
                return Err(Refused::NotNow.because("close the save slots first"));
            }
            *walk = Some(Walk::from_item(game, None)?);
        }
        Command::Choose {
            panel,
            row,
            action: 'T',
        } if panel == crate::controls::look::LIST_ITEMS.id => {
            *walk = Some(Walk::from_item(game, Some(row))?);
        }
        Command::Key { key: 'T' } if game.look_cursor().is_some() && slots.selected.is_none() => {
            let mut route = Walk::from_look(game).ok_or_else(|| {
                Refused::Unreachable.because("no known route next to this square")
            })?;
            game.cancel();
            route.due = Some(Instant::now());
            *walk = Some(route);
        }
        Command::Key { key: 'V' } if game.can_mark_recipes() && slots.selected.is_none() => {
            game.question = Some(Question::ReadRecipes);
        }
        Command::Key { key } => {
            if let Some(key) = game.scenario_step(key).map_err(Refused::session)? {
                if game.step_onto_ledge(key).map_err(Refused::session)? {
                    // The menu of the ledge answers in place of the step.
                } else if game.step_warning(key).is_some() {
                    game.question = Some(Question::Step(key));
                } else if let Some(message) = game.sight_refusal(key) {
                    // The sight stays open for a nearer square.
                    game.observe_message(message);
                } else if let Some(attack) = game.attack_warning(key) {
                    game.question = Some(Question::Attack(attack));
                } else if game.lets_go(key) {
                    game.question = Some(Question::LetGo(key));
                } else {
                    if matches!(key, '\n' | '.') {
                        save_before_sleep(None, slots, game, storage)?;
                    }
                    saved = press_key(key, game, storage)?;
                }
            }
        }
        Command::Open { key } => {
            game.cancel();
            saved = press_key(key, game, storage)?;
        }
        Command::Action { id } => {
            if slots.selected.is_some() {
                return Err(Refused::NotNow.because("choose a save slot first"));
            }
            game.scenario_action(&id).map_err(Refused::session)?;
            saved = autosaved(game, storage);
        }
        Command::Panel { id } => game.open_panel(&id).map_err(Refused::session)?,
        Command::Choose { panel, row, action } => {
            // As with a keyboard action, clear the previous notice before
            // dispatch so the selected object's reply survives the click.
            game.notice = None;
            if action == '.' && panel == "sleep" {
                save_before_sleep(Some(row), slots, game, storage)?;
            }
            game.pick(&panel, row, action).map_err(Refused::session)?;
            saved = autosaved(game, storage);
        }
        Command::Scroll { rows } => {
            let count = rows.unsigned_abs();
            if !scrollable(game) || count > SCROLL_LIMIT {
                return Err(Refused::NotNow.because("no list to scroll"));
            }
            // A click counts physical rows, even when the arrow keys skip categories.
            let key = match (game.category_navigation(), rows < 0) {
                (true, true) => 'w',
                (true, false) => 's',
                (false, true) => 'k',
                (false, false) => 'j',
            };
            for _ in 0..count {
                game.key(key).map_err(|e| Refused::NotNow.with(e))?;
            }
        }
        Command::Walk {} => match walk {
            Some(route) if route.due.is_none() => route.due = Some(Instant::now()),
            Some(_) => *walk = None,
            None => return Err(Refused::NotNow.because("no route")),
        },
        Command::Stride {} if game.autodriving().is_some() => {
            saved = press_key('.', game, storage)?;
        }
        Command::Stride {} => {
            if walk.as_ref().map_or(true, |route| route.due.is_none()) {
                return Err(Refused::NotNow.because("no route in motion"));
            }
            let mut route = walk.take().expect("started route");
            let Some(key) = route.next(game) else {
                return Err(Refused::WalkStopped.because("the way ahead changed"));
            };
            let travels = route.is_chart_walk();
            saved = press_key(key, game, storage)?;
            if saved && route.advance(game) {
                *walk = Some(route);
            } else if saved && route.is_chart_walk() {
                return Err(Refused::WalkStopped.because("cannot continue to the next waypoint"));
            } else if saved && travels {
                // Only an arrival takes the trip off the route.
                game.observe_message(crate::messages::Message::new(
                    crate::view::marks::Tone::Info,
                    "목적지에 도착했습니다.",
                    "You have reached your destination.",
                ));
            }
        }
        Command::Stop {} => {}
        Command::Back {} if slots.selected.is_some() => slots.select(None),
        Command::Back {} if game.mode == Mode::Overmap && game.overmap_search.is_some() => {
            game.overmap_search = None;
        }
        Command::Back {} => match keys::prompt_exit(game) {
            Some(key) => saved = press_key(key, game, storage)?,
            None if game.mode == Mode::Move => return Ok(Reply::Menu),
            None => game.cancel(),
        },
        Command::Restart {} => {
            if editing {
                return Err(Refused::NotNow.because("close the text field first"));
            }
            if game.stair_push.is_some() || game.stair_one_way.is_some() {
                return Err(Refused::NotNow.because("answer the stair prompt first"));
            }
            slots.select(None);
            game.question = Some(Question::Restart);
        }
        Command::Answer { yes } => match question {
            Some(Question::Restart) if yes => saved = press_key('r', game, storage)?,
            Some(Question::Step(key) | Question::LetGo(key)) if yes => {
                saved = press_key(key, game, storage)?
            }
            Some(Question::Attack(attack)) => {
                if yes && game.attack_warning(attack.key) == Some(attack) {
                    if attack.key == '.' {
                        saved = press_key(attack.key, game, storage)?;
                    } else {
                        game.confirmed_aimed_shot(attack.key)
                            .map_err(Refused::session)?;
                        saved = autosaved(game, storage);
                    }
                }
            }
            Some(Question::ReadRecipes) if yes => game.mark_recipes_read(),
            Some(
                Question::Restart
                | Question::Step(_)
                | Question::LetGo(_)
                | Question::ReadRecipes
                | Question::Meal,
            ) => {}
            None => return Err(Refused::NotNow.because("no question is open")),
        },
        Command::Slot { index } => {
            let index = index.map(usize::from);
            if index.is_some_and(|i| i >= slots.paths.len()) {
                return Err(Refused::Slot.because("no such save slot"));
            }
            slots.select(index);
        }
        Command::Load {} if slots.selected.is_none() => {
            return Err(Refused::Slot.because("select a save slot first"));
        }
        Command::Load {} => {
            let action = game.action_number();
            let read = slots.apply(Action::Read, game, storage);
            if !read.map_err(|e| Refused::Slot.with(e))? {
                return Ok(Reply::Confirm);
            }
            game.continue_from(action);
        }
        Command::Save {} if game.mission.phase == crate::mission::Phase::Dead => {
            let msg = crate::messages::Message::new(
                crate::view::marks::Tone::Warn,
                "사망 후에는 저장할 수 없습니다.",
                "Cannot save after death.",
            );
            return Err(Refused::NotNow.with(anyhow::Error::new(Said(msg))));
        }
        Command::Save {} => match slots.apply(Action::Write, game, storage) {
            Ok(true) => {
                game.forget_refusals();
                game.notice = Some(Notice::Saved);
            }
            Ok(false) => return Ok(Reply::Confirm),
            Err(error) => {
                game.notice = Some(Notice::SaveFailed);
                return Err(Refused::Slot.with(error));
            }
        },
        Command::SaveQuit {} if game.mission.phase == crate::mission::Phase::Dead => {
            return Ok(Reply::Quit);
        }
        Command::SaveQuit {} => {
            slots.select(None);
            if !slots.manual_chosen
                && storage
                    .autosave
                    .loaded_from_auto(storage.load)
                    .map_err(|error| Refused::Slot.with(error))?
            {
                let saved = storage.autosave.flush().and_then(|()| {
                    storage
                        .autosave
                        .save_for_resume(game, Some(storage.manual.path))
                });
                return match saved {
                    Ok(()) => Ok(Reply::Quit),
                    Err(error) => {
                        game.notice = Some(Notice::SaveFailed);
                        Err(Refused::Slot.with(error))
                    }
                };
            }
            let written = slots.apply(Action::Write, game, storage);
            debug_assert!(!matches!(written, Ok(false)), "the active slot is free");
            return match written {
                Ok(_) => Ok(Reply::Quit),
                Err(error) => {
                    game.notice = Some(Notice::SaveFailed);
                    Err(Refused::Slot.with(error))
                }
            };
        }
        Command::Quit {} => return Ok(Reply::Quit),
    }
    Ok(if saved { Reply::Done } else { Reply::Unsaved })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{status::Status, *};
    use crate::{
        checkpoint::{self, Autosave, Slot},
        controls::step_key,
        mission::{CampaignRules, Start},
        view::{snapshot::Snapshot, Language, View},
    };
    use crt_core::{character::CharacterOptions, Catalog, Direction, MapLibrary, Survivor};
    use std::{
        path::{Path, PathBuf},
        sync::{
            atomic::{AtomicUsize, Ordering},
            OnceLock,
        },
    };
    use unicode_width::UnicodeWidthStr;

    pub(crate) fn checkout() -> &'static (Catalog, MapLibrary) {
        static DATA: OnceLock<(Catalog, MapLibrary)> = OnceLock::new();
        DATA.get_or_init(|| {
            Catalog::load_with_start_maps(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json"),
            )
            .unwrap()
        })
    }

    /// A real new-game survivor at the BN emergency shelter.
    pub(crate) fn shelter() -> Session<'static> {
        shelter_of(42)
    }

    /// The same in the world of another seed.
    pub(crate) fn shelter_of(seed: u64) -> Session<'static> {
        shelter_with_rules(seed, CampaignRules::default())
    }

    /// The fixed east-window scripts need the shelter before the cargo ship
    /// changed overmap selection. The usual pinned release predates dark sight.
    pub(crate) fn shelter_rules() -> CampaignRules {
        CampaignRules::of_release("0.238.0").unwrap()
    }

    pub(crate) fn window_shelter() -> Session<'static> {
        shelter_with_rules(42, shelter_rules())
    }

    pub(crate) fn shelter_with_rules(seed: u64, campaign_rules: CampaignRules) -> Session<'static> {
        let (data, maps) = checkout();
        let options = CharacterOptions {
            name: Some("Kim".into()),
            scenario: "evacuee".into(),
            profession: "unemployed".into(),
            map_start: true,
            freeform: true,
            ..Default::default()
        };
        let start = Start {
            campaign: true,
            scenario_world: true,
            campaign_rules,
            frontier_spawns: Some(false),
            seed: Some(seed),
            character: Some(&options),
            survivor: Some(Survivor::new(data)),
            combat: true,
            ranged: true,
            ..Default::default()
        };
        Session::new(start.build(data, Some(maps)).unwrap())
    }

    pub(crate) fn campaign(rules: CampaignRules, quest_id: Option<&str>) -> Session<'static> {
        let (data, maps) = checkout();
        Session::new(
            Start {
                campaign: true,
                campaign_rules: rules,
                seed: Some(42),
                survivor: Some(Survivor::new(data)),
                quest_id,
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap(),
        )
    }

    pub(crate) fn encode(game: &Session) -> Vec<u8> {
        checkpoint::encode(game.mission.world.map().catalog(), game).unwrap()
    }

    /// Compare whole checkpoints. The recorded keys come first because a
    /// failure there is readable.
    pub(crate) fn assert_same(a: &Session, b: &Session, label: impl std::fmt::Debug) {
        assert_eq!(a.commands(), b.commands(), "{label:?}");
        assert!(encode(a) == encode(b), "{label:?}: other state");
    }

    /// A player without a screen: save files, slots and a route, but no
    /// terminal and no window. Tests act only through its commands.
    pub(crate) struct Table {
        folder: PathBuf,
        manual: Slot<'static>,
        autosave: Autosave<'static>,
        pub slots: Slots,
        pub walk: Option<Walk>,
    }

    impl Table {
        pub fn new(game: &Session<'static>) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let folder = std::env::temp_dir().join(format!(
                "crt-client-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&folder).unwrap();
            // Saves of a session borrow their paths for as long as its data.
            let leak = |path: PathBuf| -> &'static Path { Box::leak(path.into_boxed_path()) };
            let manual = Slot {
                path: leak(folder.join("manual")),
                data_dir: leak(folder.clone()),
                data: game.mission.world.map().catalog(),
            };
            let auto = leak(folder.join("auto"));
            Self {
                autosave: Autosave::new(&manual, Some(auto), None, game).unwrap(),
                slots: Slots::new(manual.path),
                walk: None,
                manual,
                folder,
            }
        }

        /// Run one command with the storage of this player.
        pub fn with_storage<T>(
            &mut self,
            run: impl FnOnce(&mut Slots, &mut Option<Walk>, &mut Storage<'static, '_>) -> T,
        ) -> T {
            let mut storage = Storage {
                manual: &self.manual,
                autosave: &mut self.autosave,
                maps: Some(&checkout().1),
                load: None,
            };
            run(&mut self.slots, &mut self.walk, &mut storage)
        }

        pub fn send(&mut self, cmd: Command, game: &mut Session<'static>) -> Reply {
            self.with_storage(|slots, walk, storage| {
                apply(
                    cmd,
                    game,
                    Desk {
                        slots,
                        walk,
                        storage,
                    },
                )
            })
        }

        pub fn done(&mut self, cmd: Command, game: &mut Session<'static>) {
            let reply = self.send(cmd.clone(), game);
            assert!(matches!(reply, Reply::Done), "{cmd:?}: {reply:?}");
        }

        pub fn refused(&mut self, cmd: Command, game: &mut Session<'static>, kind: Refused) {
            match self.send(cmd.clone(), game) {
                Reply::Refused(refusal) => assert_eq!(refusal.kind, kind, "{cmd:?}"),
                reply => panic!("{cmd:?}: {reply:?}"),
            }
        }

        pub fn press(&mut self, key: Input, game: &mut Session<'static>) {
            self.done(Command::Press { key }, game);
        }

        pub fn type_keys(&mut self, keys: &str, game: &mut Session<'static>) {
            for ch in keys.chars() {
                self.press(Input::Char(ch), game);
            }
        }

        pub fn click(&mut self, at: Point, button: Button, game: &mut Session<'static>) -> Reply {
            let Point { x, y } = at;
            self.send(Command::Click { x, y, button }, game)
        }

        fn file(&self, index: usize) -> Vec<u8> {
            std::fs::read(&self.slots.paths[index]).unwrap()
        }
    }

    impl Drop for Table {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// Both languages have to fit both supported terminal sizes.
    fn screens(game: &Session, label: (&str, &str)) {
        for (cols, rows) in [(56, 21), (80, 24)] {
            for language in [Language::Ko, Language::En] {
                let view = View {
                    language,
                    color: false,
                };
                let frame = view.frame(game, cols, rows);
                assert!(frame.lines().count() <= usize::from(rows), "{frame}");
                assert!(
                    frame.lines().all(|line| line.width() <= usize::from(cols)),
                    "{frame}"
                );
                assert!(frame.contains(language.text(label.0, label.1)), "{frame}");
            }
        }
    }

    pub(crate) const MODES: [Mode; 22] = [
        Mode::Move,
        Mode::Rest,
        Mode::Character,
        Mode::Crafting,
        Mode::Homestead,
        Mode::Community,
        Mode::Mobility,
        Mode::Vehicle,
        Mode::Powers,
        Mode::Tactics,
        Mode::Weather,
        Mode::Open,
        Mode::Close,
        Mode::Reach,
        Mode::Treat,
        Mode::Combat,
        Mode::Aim,
        Mode::Overmap,
        Mode::Inventory,
        Mode::Nearby,
        Mode::Carried,
        Mode::Panel,
    ];

    /// Play a whole session without a screen: move, open a list, save inside
    /// it, resume, restart and quit. A replay of the same keys, which is what
    /// --replay and --save do, has to write the same bytes. The second run
    /// uses the rules of an old campaign, which must not change either.
    #[test]
    fn a_campaign_played_with_commands_equals_its_replay() {
        for rules in [CampaignRules::default(), CampaignRules::CombatEffects] {
            let mut game = campaign(rules, None);
            let mut table = Table::new(&game);
            let fresh = encode(&game);
            let mut typed = campaign(rules, None);
            let same = |table: &Table, typed: &Session| {
                let expected = encode(typed);
                assert!(table.file(0) == expected, "{rules:?}");
            };
            table.type_keys("aeddva", &mut game);
            table.done(Command::Open { key: ';' }, &mut game);
            table.press(Input::Down, &mut game);
            screens(&game, ("소지품", "CARRIED"));
            // No save holds the reason under a menu, so it leaves with it.
            game.vehicle.blocked = true;
            game.powers.blocked = true;
            table.done(Command::Save {}, &mut game);
            assert_eq!(game.notice, Some(Notice::Saved));
            assert!(!game.vehicle.blocked && !game.powers.blocked);
            typed.replay("aeddva;s").unwrap();
            same(&table, &typed);

            // Resume in the middle of the list and go on from there.
            table.done(Command::Slot { index: Some(0) }, &mut game);
            assert!(matches!(
                table.send(Command::Load {}, &mut game),
                Reply::Confirm
            ));
            table.done(Command::Load {}, &mut game);
            assert_eq!(game.mode, Mode::Carried);
            assert_same(&game, &typed, ());
            table.press(Input::Esc, &mut game);
            for key in [Input::Down, Input::Down, Input::Left, Input::Char('5')] {
                table.press(key, &mut game);
            }
            table.press(Input::Char('P'), &mut game);
            typed.replay(";ssa5").unwrap();
            same(&table, &typed);

            table.done(Command::Restart {}, &mut game);
            table.done(Command::Answer { yes: true }, &mut game);
            assert!(encode(&game) == fresh);
            assert!(matches!(
                table.send(Command::Quit {}, &mut game),
                Reply::Quit
            ));
            assert!(matches!(
                table.send(Command::Back {}, &mut game),
                Reply::Menu
            ));
            assert!(encode(&game) == fresh);
        }
    }

    /// Sixty turns make an autosave due. It has to be written by the command
    /// that ends the last turn, while free browsing never writes one.
    #[test]
    fn autosave_follows_commands_that_take_time() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let auto = table.folder.join("auto");
        table.type_keys(&"5".repeat(59), &mut game);
        table.type_keys(";", &mut game);
        table.done(Command::Scroll { rows: 1 }, &mut game);
        table.done(Command::Back {}, &mut game);
        assert!(!auto.exists());
        table.type_keys("5", &mut game);
        assert_eq!(std::fs::read(auto).unwrap(), encode(&game));
    }

    /// A directory takes the place of the autosave file, so that every turn
    /// from the sixtieth on fails to write it. Each of these turns reports its
    /// own failure. The slot screen succeeds although the old warning is still
    /// shown. A later turn can write the file again.
    #[test]
    fn only_the_command_that_failed_to_save_reports_it() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let auto = table.folder.join("auto");
        std::fs::create_dir(&auto).unwrap();
        table.type_keys(&"5".repeat(59), &mut game);
        for _ in 0..2 {
            let turn = table.send(Command::Key { key: '5' }, &mut game);
            assert!(matches!(turn, Reply::Unsaved), "{turn:?}");
            for index in [Some(0), None] {
                table.done(Command::Slot { index }, &mut game);
                assert_eq!(game.notice, Some(Notice::SaveFailed));
            }
        }
        // Even a free key tries again while the autosave is overdue.
        let list = table.send(Command::Key { key: ';' }, &mut game);
        assert!(matches!(list, Reply::Unsaved), "{list:?}");
        table.done(Command::Back {}, &mut game);
        std::fs::remove_dir(&auto).unwrap();
        table.type_keys("5", &mut game);
        assert_eq!(game.notice, None);
        assert_eq!(std::fs::read(auto).unwrap(), encode(&game));
    }

    /// Choose a slot, confirm an overwrite and read it back with Slot, Save
    /// and Load alone. A load without a choice is refused, another command
    /// withdraws the confirmation, and a refusal shows no file path.
    #[test]
    fn slots_need_a_choice_and_a_confirmation() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let start = encode(&game);
        table.refused(Command::Load {}, &mut game, Refused::Slot);
        table.refused(Command::Slot { index: Some(4) }, &mut game, Refused::Slot);
        let second = Command::Slot { index: Some(1) };
        table.done(second.clone(), &mut game);
        table.done(Command::Save {}, &mut game);
        assert_eq!((table.slots.active, table.slots.selected), (1, None));
        assert_eq!(table.file(1), start);

        table.type_keys("55", &mut game);
        let later = encode(&game);
        table.done(second.clone(), &mut game);
        let confirm = |reply| assert!(matches!(reply, Reply::Confirm), "{reply:?}");
        confirm(table.send(Command::Save {}, &mut game));
        // Load is another request, so it asks again instead of confirming.
        confirm(table.send(Command::Load {}, &mut game));
        confirm(table.send(Command::Save {}, &mut game));
        table.done(second.clone(), &mut game);
        confirm(table.send(Command::Save {}, &mut game));
        assert_eq!(table.file(1), start);
        table.done(Command::Save {}, &mut game);
        assert_eq!(table.file(1), later);

        table.type_keys("5", &mut game);
        table.done(second, &mut game);
        confirm(table.send(Command::Load {}, &mut game));
        assert_ne!(encode(&game), later);
        table.done(Command::Load {}, &mut game);
        assert!(encode(&game) == later);

        std::fs::write(&table.slots.paths[2], "unrelated").unwrap();
        table.done(Command::Slot { index: Some(2) }, &mut game);
        confirm(table.send(Command::Load {}, &mut game));
        let Reply::Refused(refusal) = table.send(Command::Load {}, &mut game) else {
            panic!("an unrelated file is no save");
        };
        assert_eq!(
            serde_json::to_string(&refusal).unwrap(),
            r#"{"kind":"slot"}"#
        );
        let folder = table.folder.to_str().unwrap();
        assert!(!refusal.to_string().contains(folder));
        assert!(format!("{:#}", refusal.detail).contains(folder));
        assert!(encode(&game) == later);
        table.done(Command::Back {}, &mut game);
        assert_eq!(table.slots.selected, None);
    }

    /// Esc on the map asks for the main menu, as in BN, and never ends the
    /// game. Save and quit writes the active slot first, also from the slot
    /// screen. When the file cannot be written, here because a folder has
    /// its name, the game goes on.
    #[test]
    fn esc_asks_for_the_menu_and_save_and_quit_needs_a_save() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        table.type_keys("a5", &mut game);
        let played = encode(&game);
        let esc = Command::Press { key: Input::Esc };
        for _ in 0..3 {
            assert!(matches!(table.send(esc.clone(), &mut game), Reply::Menu));
        }
        assert!(encode(&game) == played);

        std::fs::create_dir(&table.slots.paths[0]).unwrap();
        table.refused(Command::SaveQuit {}, &mut game, Refused::Slot);
        assert_eq!(game.notice, Some(Notice::SaveFailed));
        std::fs::remove_dir(&table.slots.paths[0]).unwrap();
        table.done(Command::Slot { index: Some(2) }, &mut game);
        assert!(matches!(
            table.send(Command::SaveQuit {}, &mut game),
            Reply::Quit
        ));
        assert_eq!(table.file(0), encode(&game));
        assert!(!table.slots.paths[2].exists());
    }

    /// The slot screen covers the game. Its keys choose and confirm slots,
    /// and neither a letter nor a click reaches the survivor behind it.
    #[test]
    fn the_slot_screen_keeps_keys_and_clicks_from_the_game() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let before = encode(&game);
        table.done(Command::Slot { index: Some(0) }, &mut game);
        table.press(Input::Up, &mut game);
        assert_eq!(table.slots.selected, Some(3));
        table.press(Input::Down, &mut game);
        assert_eq!(table.slots.selected, Some(0));
        table.press(Input::Char('3'), &mut game);
        assert_eq!(table.slots.selected, Some(2));
        let mut ignored = vec![Command::Click {
            x: game.mission.world.player().x,
            y: game.mission.world.player().y,
            button: Button::Primary,
        }];
        ignored.extend(
            [Input::Enter, Input::Char('q'), Input::Char('5')].map(|key| Command::Press { key }),
        );
        for cmd in ignored {
            assert!(matches!(table.send(cmd, &mut game), Reply::Ignored));
        }
        table.press(Input::Char('p'), &mut game);
        assert_eq!(table.file(2), before);
        table.done(Command::Slot { index: Some(2) }, &mut game);
        table.press(Input::Esc, &mut game);
        assert_eq!(table.slots.selected, None);
        assert!(encode(&game) == before);
    }

    /// In every mode the letter r in Key or Open would run into the restart.
    /// Both are refused before anything changes, in either case. Restart and
    /// the physical key ask, and a yes gives the result that r has always given.
    #[test]
    fn only_restart_asks_and_only_a_yes_restarts() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let fresh = encode(&game);
        table.type_keys("a", &mut game);
        let moved = game.mission.clone();
        for mode in MODES {
            for cmd in ['r', 'R']
                .into_iter()
                .flat_map(|key| [Command::Key { key }, Command::Open { key }])
            {
                game.mode = mode;
                table.refused(cmd, &mut game, Refused::NotNow);
                assert_eq!((game.mode, game.commands()), (mode, "a"));
                assert_eq!(
                    game.mission.world.elapsed_moves(),
                    moved.world.elapsed_moves()
                );
            }
            for cmd in [
                Command::Restart {},
                Command::Press {
                    key: Input::Char('R'),
                },
            ] {
                let mut run = Session::new(game.initial.clone());
                run.key('a').unwrap();
                run.mode = mode;
                table.done(cmd, &mut run);
                assert_eq!((run.mode, run.commands()), (mode, "a"));
                assert_eq!(run.question, Some(Question::Restart));
                table.done(Command::Answer { yes: true }, &mut run);
                assert!(encode(&run) == fresh, "{mode:?}");
            }
        }
        // In a text field r is a letter. Open would close the field first.
        game.mode = Mode::Move;
        table.type_keys(";/", &mut game);
        table.done(Command::Key { key: 'r' }, &mut game);
        table.press(Input::Char('R'), &mut game);
        table.refused(Command::Open { key: 'r' }, &mut game, Refused::NotNow);
        table.refused(Command::Restart {}, &mut game, Refused::NotNow);
        assert_eq!(game.menu.filter, "rr");
        assert_eq!(game.commands(), "a");
    }

    /// The scavenger of a real assignment can be persuaded with the listed
    /// key +, typed or chosen. The physical key P saves the open conversation.
    /// The session letter p of older replay files still means the same.
    #[test]
    fn plus_persuades_and_the_physical_p_saves() {
        // Residents who judge foes change the walk to the scavenger.
        let mut game = campaign(CampaignRules::pinned(), Some("MISSION_SCIENCE_REP_1"));
        let mut table = Table::new(&game);
        let mut keys = String::from("\"a.aeddvag");
        table.type_keys(&keys, &mut game);
        let gate = game.mission.region_exit(Direction::East).unwrap();
        while game.mission.world.player() != gate {
            table.type_keys(">", &mut game);
            keys.push('>');
        }
        table.type_keys("d", &mut game);
        keys.push('d');
        let id = game.mission.world.supply_drop().unwrap().scavenger;
        for _ in 0..140 {
            let world = &game.mission.world;
            let at = world.npc(id).unwrap().position;
            let route = Direction::ALL
                .into_iter()
                .filter_map(|dir| at.neighbor(dir))
                .filter_map(|p| world.walking_route_avoiding(p, Some(at)))
                .min_by_key(|route| route.moves)
                .unwrap();
            let Some(&step) = route.steps.first() else {
                break;
            };
            table.type_keys(&step_key(step).to_string(), &mut game);
            keys.push(step_key(step));
        }
        table.type_keys("\"", &mut game);
        for language in [Language::Ko, Language::En] {
            let entry = ('+', language.text("설득", "Persuade"));
            assert!(language.actions(&game).1.contains(&entry));
        }
        let talk = game.community.input;
        table.press(Input::Char('p'), &mut game);
        assert_eq!(game.community.input, talk);
        assert_eq!(table.file(0), encode(&game));
        for command in [
            Command::Key { key: 'p' },
            Command::Key { key: '+' },
            Command::Press {
                key: Input::Char('+'),
            },
        ] {
            table.done(Command::Key { key: 'i' }, &mut game);
            assert_eq!(game.community.input, talk);
            table.done(command, &mut game);
            assert_eq!(
                game.community.input,
                crate::controls::CommunityInput::Persuade
            );
        }
        let mut typed = Session::new(game.initial.clone());
        typed.replay(&keys).unwrap();
        typed.replay("\"p.").unwrap();
        table.press(Input::Enter, &mut game);
        assert_eq!(game.commands(), typed.commands());
        assert_same(&game, &typed, ());

        // The recorded p must not make the save unreadable. A slot is read
        // before it is written again, so save twice into the same file.
        assert!(game.commands().ends_with("\"p."));
        table.done(Command::Save {}, &mut game);
        table.done(Command::Save {}, &mut game);
        let (data, maps) = checkout();
        let copy = checkpoint::decode_with_maps(&table.file(0), data, maps).unwrap();
        assert_same(&game, &copy, "loaded");
    }

    /// Give the survivor experience and buy a skill from the script of a mod.
    /// The purchase records a percent sign. The game must still be saved
    /// twice into one file and loaded again with the same approved script.
    #[cfg(feature = "lua")]
    #[test]
    fn a_bought_skill_can_be_saved_and_loaded() {
        let mods = ["skills_through_kills"];
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/mods");
        let plan = crt_core::mods::ModIndex::discover(&root)
            .unwrap()
            .resolve_existing(&mods)
            .unwrap();
        let ids: Vec<_> = plan.ids().map(str::to_owned).collect();
        let (data, maps) = Box::leak(Box::new(plan.load_with_start_maps().unwrap()));
        let approved = mods.map(str::to_owned);
        let setup: crate::compat::Compatibility = serde_json::from_value(serde_json::json!({
            "imported": null,
            "mods": {
                "ids": ids,
                "hash": data.mod_hash(),
                "lua_ids": approved,
                "lua_hash": data.start_lua(&mods).unwrap().hash(),
            },
        }))
        .unwrap();
        let mut mission = Start {
            campaign: true,
            seed: Some(42),
            survivor: Some(Survivor::new(data)),
            ..Default::default()
        }
        .build(data, Some(maps))
        .unwrap();
        crate::compat::activate(&mut mission, data, Some(setup.clone()), &approved).unwrap();
        mission.compatibility = Some(std::sync::Arc::new(setup));
        let mut game = Session::new(mission);
        let mut table = Table::new(&game);
        // Kills give experience as a stored value of the script.
        let mut file: serde_json::Value = serde_json::from_slice(&encode(&game)).unwrap();
        let values = &mut file["game"]["state"]["world"]["lua_storage"]["@avatar"];
        values["skills_through_kills_xp"] = serde_json::json!({"text": "20"});
        let earned = checkpoint::signed(file).unwrap();
        std::fs::write(&table.slots.paths[0], earned).unwrap();
        let load = |table: &Table| {
            let saved = checkpoint::load(&table.slots.paths[0]).unwrap();
            checkpoint::restore_authorized(saved, data, Some(maps), &approved).unwrap()
        };
        game = load(&table);
        table.type_keys("%]", &mut game);
        assert!(game.lua_skill_selection().is_some());
        table.press(Input::Enter, &mut game);
        assert!(game.commands().ends_with("%]y%"), "{}", game.commands());
        table.done(Command::Save {}, &mut game);
        table.done(Command::Save {}, &mut game);
        assert_same(&game, &load(&table), "loaded");
        // Without a script the same key is still no recorded action.
        let mut file: serde_json::Value = serde_json::from_slice(&table.file(0)).unwrap();
        file["game"]["compatibility"] = serde_json::Value::Null;
        let edited = checkpoint::signed(file).unwrap();
        assert!(checkpoint::decode_with_maps(&edited, data, maps).is_err());
    }

    /// Text is refused without an open field and with a control character.
    /// Letters that are commands elsewhere stay letters. When a full stop
    /// closes the field, the rest is dropped instead of acting on the game.
    #[test]
    fn text_never_becomes_a_command() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let text = |text: &str| Command::Text { text: text.into() };
        table.type_keys("a;", &mut game);
        let before = encode(&game);
        table.refused(text("qpr"), &mut game, Refused::NotNow);
        table.type_keys("/", &mut game);
        for control in ["ab\n", "\u{8}", "\u{1b}"] {
            table.refused(text(control), &mut game, Refused::Text);
            assert_eq!(game.menu.filter, "");
        }
        // A text that does not fit leaves nothing behind.
        table.refused(text(&"q".repeat(300)), &mut game, Refused::Text);
        assert_eq!(game.menu.filter, "");
        table.done(text("qPr"), &mut game);
        assert_eq!(game.menu.filter, "qpr");
        screens(&game, ("qpr", "qpr"));

        // Resume in the middle of the word.
        table.done(Command::Save {}, &mut game);
        table.done(Command::Slot { index: Some(0) }, &mut game);
        assert!(matches!(
            table.send(Command::Load {}, &mut game),
            Reply::Confirm
        ));
        table.done(Command::Load {}, &mut game);
        assert!(game.editing());
        table.done(text("rq.rpq5"), &mut game);
        assert!(!game.editing());
        assert_eq!(
            (game.mode, game.menu.filter.as_str()),
            (Mode::Carried, "qprrq")
        );
        assert_eq!(game.commands(), "a");
        table.done(Command::Back {}, &mut game);
        table.type_keys(";", &mut game);
        assert!(encode(&game) == before);

        // A pet name accepts Hangul and keeps upper case.
        table.done(Command::Back {}, &mut game);
        game.mode = Mode::Mobility;
        game.mobility.pet_name = Some(String::new());
        table.done(text("QRP 온별"), &mut game);
        assert_eq!(game.mobility.pet_name.as_deref(), Some("QRP 온별"));
        table.refused(text("가나다라마바사"), &mut game, Refused::Text);
        assert_eq!(game.mobility.pet_name.as_deref(), Some("QRP 온별"));
        assert_eq!(game.commands(), "a");
    }

    /// In a list J and K only move the cursor. On the map they are steps, on
    /// the drive screen K switches the freezers, and while a drop square is
    /// chosen J drops the item. Scroll is refused there.
    #[test]
    fn scrolling_is_free_and_only_works_in_lists() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let before = encode(&game);
        table.refused(Command::Scroll { rows: 1 }, &mut game, Refused::NotNow);
        for mode in MODES {
            game.mode = mode;
            if !scrollable(&game) {
                table.refused(Command::Scroll { rows: -1 }, &mut game, Refused::NotNow);
                assert_eq!(game.mode, mode);
            }
        }
        game.mode = Mode::Move;
        table.type_keys(",", &mut game);
        table.done(Command::Scroll { rows: 3 }, &mut game);
        let mut typed = Session::new(game.initial.clone());
        typed.replay(",jjj").unwrap();
        assert_same(&game, &typed, ());
        table.done(Command::Scroll { rows: -2 }, &mut game);
        typed.replay("kk").unwrap();
        assert_same(&game, &typed, ());
        table.refused(
            Command::Scroll { rows: i32::MIN },
            &mut game,
            Refused::NotNow,
        );
        assert_same(&game, &typed, ());
        game.menu.aiming = true;
        table.refused(Command::Scroll { rows: 1 }, &mut game, Refused::NotNow);
        table.done(Command::Back {}, &mut game);
        assert!(encode(&game) == before);
        // While a filter is typed J is a letter. The snapshot has to say so.
        table.type_keys(";", &mut game);
        for (key, free) in [('/', false), ('.', true)] {
            table.type_keys(&key.to_string(), &mut game);
            assert_eq!(
                Snapshot::new(&game, Status::default(), Language::En).scrollable,
                free
            );
            match table.send(Command::Scroll { rows: 1 }, &mut game) {
                Reply::Done => assert!(free),
                reply => assert!(!free && matches!(reply, Reply::Refused(_)), "{reply:?}"),
            }
        }
    }

    /// Enter on the map used to wait a turn in the SDL client. It means
    /// nothing now, also in a direction prompt. '.' and '5' still wait.
    #[test]
    fn enter_on_the_map_takes_no_time() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let before = encode(&game);
        for mode in [Mode::Move, Mode::Open, Mode::Close, Mode::Reach] {
            game.mode = mode;
            let enter = Command::Press { key: Input::Enter };
            assert!(matches!(table.send(enter, &mut game), Reply::Ignored));
            assert_eq!(game.mode, mode);
        }
        game.mode = Mode::Move;
        assert!(encode(&game) == before);
        table.type_keys(".5", &mut game);
        assert_eq!(game.mission.world.elapsed_moves(), 200);
    }

    /// Ride a real bicycle from its console. The arrows have to write the
    /// same checkpoint as WASD, also after a save in the middle of the ride.
    /// Before boarding and before the engine runs they take no time.
    /// Pinned because residents fighting at the doorway delay this route.
    #[test]
    fn drive_screen_arrows_equal_wasd() {
        const PARKED: &str = "aeddvawssssssssssssss1aaa$";
        let arrows = [
            (Input::Up, 'w'),
            (Input::Left, 'a'),
            (Input::Down, 's'),
            (Input::Right, 'd'),
        ];
        let mut game = campaign(CampaignRules::pinned(), None);
        let mut table = Table::new(&game);
        table.type_keys(PARKED, &mut game);
        let parked = encode(&game);
        for (key, _) in arrows {
            table.refused(Command::Press { key }, &mut game, Refused::NotNow);
            assert_eq!(game.mode, Mode::Vehicle);
            assert!(encode(&game) == parked, "{key:?}");
        }
        table.type_keys("b$", &mut game);
        let boarded = encode(&game);
        for (key, _) in arrows {
            table.refused(Command::Press { key }, &mut game, Refused::NotNow);
            assert!(encode(&game) == boarded, "{key:?}");
        }
        table.type_keys("ew$", &mut game);
        screens(&game, ("차량", "VEHICLE"));
        table.done(Command::Save {}, &mut game);
        for (key, letter) in arrows {
            table.done(Command::Slot { index: Some(0) }, &mut game);
            assert!(matches!(
                table.send(Command::Load {}, &mut game),
                Reply::Confirm
            ));
            table.done(Command::Load {}, &mut game);
            let before = game.mission.world.elapsed_moves();
            table.press(key, &mut game);
            assert!(game.mission.world.elapsed_moves() > before);
            let mut typed = Session::new(game.initial.clone());
            typed.replay(PARKED).unwrap();
            typed.replay("b$ew$").unwrap();
            typed.key(letter).unwrap();
            assert_same(&game, &typed, key);
        }
    }

    fn samples() -> Vec<Command> {
        let mut samples: Vec<_> = [
            Input::Char('한'),
            Input::Up,
            Input::Down,
            Input::Left,
            Input::Right,
            Input::Enter,
            Input::Esc,
            Input::Backspace,
            Input::PageUp,
            Input::PageDown,
            Input::Home,
            Input::End,
        ]
        .map(|key| Command::Press { key })
        .into();
        samples.extend([
            Command::Text {
                text: "온별 \"q\"".into(),
            },
            Command::SubmitEdit {
                editor: "trade".into(),
                previous: "이전".into(),
                text: "new".into(),
            },
            Command::Key { key: 'p' },
            Command::Open { key: '\u{8}' },
            Command::Scroll { rows: -3 },
            Command::Click {
                x: 7,
                y: u16::MAX,
                button: Button::Primary,
            },
            Command::Click {
                x: 0,
                y: 0,
                button: Button::Secondary,
            },
            Command::MapClick {
                origin: [-24, 9, -2],
                at: [25, 3],
                action: 7,
                mode: Mode::Move,
                button: Button::Primary,
                travel: true,
            },
            Command::Walk {},
            Command::Stride {},
            Command::StrideAhead {},
            Command::Stop {},
            Command::AnswerStop {
                serial: 42,
                yes: false,
            },
            Command::Back {},
            Command::Restart {},
            Command::Answer { yes: true },
            Command::Slot { index: Some(3) },
            Command::Slot { index: None },
            Command::Save {},
            Command::SaveQuit {},
            Command::Load {},
            Command::Quit {},
            Command::Action { id: "read".into() },
            Command::StartLook {
                origin: [-2, 3, -1],
                at: [82, 123],
                action: 19,
            },
            Command::LookAt {
                origin: [-2, 3, -1],
                at: [82, 123],
                key: 'e',
            },
            Command::MapNote {
                at: [-2, 3, -1],
                action: crate::map_notes::NoteAction::Set {
                    previous: None,
                    text: "N:대피소".into(),
                },
            },
            Command::Panel { id: "diary".into() },
            Command::Choose {
                panel: "diary".into(),
                row: u64::MAX,
                action: 'e',
            },
        ]);
        samples
    }

    /// Commands arrive as JSON from a front end in another process. Every
    /// variant has to survive the trip, and an unknown command or one extra
    /// field on any variant is an error instead of being dropped.
    #[test]
    fn json_keeps_every_command_and_refuses_unknown_parts() {
        // This match makes a new variant fail to compile until it is counted.
        let number = |cmd: &Command| match cmd {
            Command::Press { .. } => 0,
            Command::Text { .. } => 1,
            Command::Key { .. } => 2,
            Command::Open { .. } => 3,
            Command::Scroll { .. } => 4,
            Command::Click { .. } => 5,
            Command::WindowClick { .. } | Command::WindowAdjacent { .. } => {
                unreachable!("internal web command")
            }
            Command::Walk {} => 6,
            Command::Stride {} => 7,
            Command::Stop {} => 8,
            Command::Back {} => 9,
            Command::Restart {} => 10,
            Command::Slot { .. } => 11,
            Command::Save {} => 12,
            Command::Load {} => 13,
            Command::Quit {} => 14,
            Command::Panel { .. } => 15,
            Command::Choose { .. } => 16,
            Command::Answer { .. } => 17,
            Command::SaveQuit {} => 18,
            Command::Action { .. } => 19,
            Command::MapNote { .. } => 20,
            Command::LookAt { .. } => 21,
            Command::SubmitEdit { .. } => 22,
            Command::MapClick { .. } => 23,
            Command::StartLook { .. } => 24,
            Command::StrideAhead {} => 25,
            Command::AnswerStop { .. } => 26,
        };
        let internal = Command::WindowClick {
            at: Point { x: 1, y: 2 },
        };
        assert!(serde_json::to_value(internal).is_err());
        assert!(serde_json::to_value(Command::WindowAdjacent {
            direction: crt_core::Direction::West,
        })
        .is_err());
        assert!(
            serde_json::from_str::<Command>(r#"{"cmd":"window_adjacent","direction":"west"}"#)
                .is_err()
        );
        assert!(
            serde_json::from_str::<Command>(r#"{"cmd":"window_click","at":{"x":1,"y":2}}"#)
                .is_err()
        );
        let mut seen = std::collections::BTreeSet::new();
        for cmd in samples() {
            seen.insert(number(&cmd));
            let text = serde_json::to_string(&cmd).unwrap();
            assert_eq!(serde_json::from_str::<Command>(&text).unwrap(), cmd);
            let mut value = serde_json::to_value(&cmd).unwrap();
            assert_eq!(
                serde_json::from_value::<Command>(value.clone()).unwrap(),
                cmd
            );
            value["extra"] = serde_json::json!(1);
            assert!(
                serde_json::from_value::<Command>(value.clone()).is_err(),
                "{value}"
            );
            assert!(serde_json::from_str::<Command>(&value.to_string()).is_err());
        }
        assert_eq!(
            seen.into_iter().collect::<Vec<_>>(),
            (0..27).collect::<Vec<_>>()
        );
        assert_eq!(
            serde_json::to_string(&Command::Save {}).unwrap(),
            r#"{"cmd":"save"}"#
        );
        for text in [
            r#"{"cmd":"panel"}"#,
            r#"{"cmd":"choose","panel":"diary","row":-1,"action":"e"}"#,
            r#"{"cmd":"Save"}"#,
            r#"{"cmd":"key","key":"ab"}"#,
            r#"{"cmd":"click","x":-1,"y":0,"button":"primary"}"#,
            r#"{"cmd":"press","key":"tab"}"#,
            r#"{"cmd":"answer"}"#,
            r#"{"key":"a"}"#,
            r#""save""#,
        ] {
            assert!(serde_json::from_str::<Command>(text).is_err(), "{text}");
        }
    }

    /// The y coordinate of an actual vehicle row can push it beyond a
    /// browser's exact integers. Check the row and its click command at the
    /// boundary and with that packed key, including older numeric requests.
    #[test]
    fn browser_keeps_large_panel_row_ids() {
        use crate::{controls::look::Key, view::panels::PanelRow};
        use serde_json::json;

        let vehicle = Key::Vehicle(7, Point { x: 43, y: 72 }).id();
        assert_ne!(vehicle as f64 as u64, vehicle);
        let limit = 1_u64 << 53;
        for id in [1, limit - 1, limit, limit + 1, vehicle, u64::MAX] {
            let mut row = PanelRow::new(id, ["car"]);
            row.command = Command::Choose {
                panel: "listitems".into(),
                row: id,
                action: '.',
            };
            let wire = serde_json::to_value(&row).unwrap();
            let expected = if id < limit {
                json!(id)
            } else {
                json!(id.to_string())
            };
            assert_eq!(wire["id"], expected);
            assert_eq!(wire["command"]["row"], expected);
            let mut click = wire["command"].clone();
            assert_eq!(
                serde_json::from_str::<Command>(&click.to_string()).unwrap(),
                row.command
            );
            click["row"] = json!(id);
            assert_eq!(
                serde_json::from_value::<Command>(click).unwrap(),
                row.command
            );
        }
        for text in [
            "",
            "1",
            "+9007199254740992",
            "09007199254740992",
            "18446744073709551616",
        ] {
            let click = json!({"cmd":"choose","panel":"listitems","row":text,"action":"."});
            assert!(serde_json::from_value::<Command>(click).is_err(), "{text}");
        }
    }

    /// Both clients have to change the game through apply. This reads their
    /// source, without tests and comments, and looks for any call around it.
    #[test]
    fn front_ends_never_change_a_session_themselves() {
        for (name, source) in [
            ("terminal.rs", include_str!("terminal.rs")),
            ("graphics/mod.rs", include_str!("graphics/mod.rs")),
            ("graphics/draw.rs", include_str!("graphics/draw.rs")),
            ("graphics/terrain.rs", include_str!("graphics/terrain.rs")),
        ] {
            let code: String = source
                .split("#[cfg(test)]")
                .next()
                .unwrap()
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .flat_map(str::split_whitespace)
                .collect();
            for call in [
                ".key(",
                ".cancel(",
                ".replay(",
                ".open_panel(",
                ".choose(",
                ".move_cursor(",
                ".select(",
                ".after_input(",
                ".notice=Some",
                ".question=",
                ".refused=",
                "slot.save(",
                "manual.save(",
                "autosave.save(",
                "slots.apply(",
                "Slot{path",
                "Walk::plan(",
                "checkpoint::load(",
                "checkpoint::restore",
                "checkpoint::encode(",
            ] {
                assert!(!code.contains(call), "{name} calls {call}");
            }
            if name == "terminal.rs" {
                assert_eq!(code.matches("client::apply(").count(), 1, "{name}");
            } else if name == "graphics/mod.rs" {
                assert_eq!(code.matches("client::apply_window(").count(), 1, "{name}");
                assert_eq!(code.matches("client::apply(").count(), 0, "{name}");
            }
        }
    }

    /// `apply_window` routes window commands through `apply` and clears the
    /// terminal refusal line inside `client` so `graphics` never mutates `Session`.
    #[cfg(feature = "graphics")]
    #[test]
    fn apply_window_clears_terminal_refusal_flag() {
        let mut game = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let cmd = Command::Panel {
            id: "nonexistent".into(),
        };
        let refused = table.with_storage(|slots, walk, storage| {
            apply_window(
                cmd,
                &mut game,
                Desk {
                    slots,
                    walk,
                    storage,
                },
            )
        });
        assert!(matches!(refused, Reply::Refused(_)));
        assert!(game.refused.is_none());
    }

    /// What: `Command::SaveQuit` after resuming from `--autosave` without
    /// choosing a manual slot updates only the autosave and leaves manual slot
    /// 1 and its backup intact.
    /// Why: covers `#296` directly in `client::apply` in addition to web.
    /// How: configure `Autosave` with `load = Some(&auto_path)`, create distinct
    /// slot 1 and backup files, advance one turn, send `Command::SaveQuit`,
    /// and compare all three files byte-for-byte.
    #[test]
    fn save_quit_after_autosave_resume_writes_only_autosave() {
        let dir = std::env::temp_dir().join(format!("crt-save-quit-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let data_dir = dir.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let hero_path = dir.join("hero.json");
        let bak_path = dir.join("hero.json.bak");
        let auto_path = dir.join("auto.json");
        let (data, maps) = checkout();
        let mut game = shelter_of(42);
        let manual = Slot {
            path: &hero_path,
            data_dir: &data_dir,
            data,
        };
        game.replay(".").unwrap();
        manual.save(&game).unwrap();
        let bak_bytes = std::fs::read(&hero_path).unwrap();
        game.replay(".").unwrap();
        manual.save(&game).unwrap();
        let hero_bytes = std::fs::read(&hero_path).unwrap();
        assert_eq!(std::fs::read(&bak_path).unwrap(), bak_bytes);
        game.replay(".").unwrap();
        let mut autosave =
            Autosave::new(&manual, Some(&auto_path), Some(&auto_path), &game).unwrap();
        autosave.save(&game).unwrap();
        game.replay(".").unwrap();
        let expected_auto = encode(&game);

        let mut slots = Slots::for_load(&hero_path, Some(&auto_path));
        let mut walk = None;
        let mut storage = Storage {
            manual: &manual,
            autosave: &mut autosave,
            maps: Some(maps),
            load: Some(&auto_path),
        };
        let reply = apply(
            Command::SaveQuit {},
            &mut game,
            Desk {
                slots: &mut slots,
                walk: &mut walk,
                storage: &mut storage,
            },
        );
        assert!(matches!(reply, Reply::Quit));
        assert_eq!(std::fs::read(&hero_path).unwrap(), hero_bytes);
        assert_eq!(std::fs::read(&bak_path).unwrap(), bak_bytes);
        assert_eq!(std::fs::read(&auto_path).unwrap(), expected_auto);
        drop(autosave);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
