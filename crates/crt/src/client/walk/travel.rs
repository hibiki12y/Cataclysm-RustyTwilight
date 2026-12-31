//! W stages a route on the owner's map. After a second W and an explicit
//! answer, the ordinary stride timer carries it out one visible leg at a time.
use std::{collections::VecDeque, time::Instant};

use anyhow::{ensure, Result};
use crt_core::{Direction, Outcome, Point};

use super::{
    cannot_walk, danger,
    overmap::{destination, distance},
    Mode, RouteStop, Session, Walk,
};
use crate::{
    client::{keys, Command, Input, Reply},
    controls::rest::{close_threat, Vigil},
    map_notes::{NoteAction, TravelError},
    messages::Message,
    view::{marks::Tone, scenario_route, Language},
};

/// `cancel_auto_move` with its reason. The route waits for the answer.
pub(crate) struct StopQuestion {
    pub serial: u32,
    pub text: Message,
}

impl StopQuestion {
    fn new(serial: u32, ko: &str, en: &str) -> Self {
        let ko = format!("{ko} 자동 이동을 취소합니까?");
        let en = format!("{en} Cancel Auto-move?");
        let text = Message::new(Tone::Warn, &ko, &en);
        Self { serial, text }
    }
}

pub(super) struct Itinerary {
    remaining: VecDeque<[i32; 3]>,
    /// Replanning must get strictly closer. A wall or the end of the
    /// visible approach cannot send the survivor back and forth forever.
    distance: u16,
    /// The route stays intact while the owner decides whether to stop.
    confirm_stop: Option<StopQuestion>,
    /// When an enemy who was very close last asked to stop. BN asks before
    /// each step, so a No is good for the step that follows.
    warned: Option<u64>,
    /// What the next step compares to find out what is new.
    known: Vigil,
    /// The time at which the player opened a window that BN shows on the way.
    /// The trip waits until it is closed.
    reading: Option<u64>,
}

/// Whether a window is open that `handle_key_blocking_activity` shows.
fn reads(game: &Session) -> bool {
    game.mode == Mode::Character
        || game
            .panel()
            .is_some_and(|menu| matches!(menu.id.as_str(), "messages" | "help"))
}

/// Whether BN ignores a command on the way. `handle_key_blocking_activity`
/// shows the survivor, the messages and the help. Saving and the end of the
/// game are the front end's, and a question or a list takes its own answer.
fn ignored(game: &Session, cmd: &Command) -> bool {
    if game.mode != Mode::Move || game.question.is_some() || game.panel().is_some() {
        return false;
    }
    let typed = match *cmd {
        Command::Press { key } => keys::translate(key, game),
        _ => None,
    };
    match typed.as_ref().unwrap_or(cmd) {
        Command::Key { key } | Command::Open { key } => !matches!(key, '%' | '\\'),
        Command::Panel { id } => !matches!(id.as_str(), "messages" | "help"),
        Command::Save {}
        | Command::SaveQuit {}
        | Command::Load {}
        | Command::Slot { .. }
        | Command::Quit {} => false,
        _ => true,
    }
}

impl Itinerary {
    fn leg(&mut self, game: &Session) -> Option<Walk> {
        let world = &game.mission.world;
        if world.knocked_down() || world.peeked_edge().is_some() {
            return None;
        }
        let next = *self.remaining.front()?;
        let last = self.remaining.len() == 1;
        let (window, goal) = destination(game, next, last)?;
        let mut here = game.mission.world.player();
        window.translate(&mut here);
        let gap = distance(here, goal);
        if gap >= self.distance {
            return None;
        }
        self.distance = gap;
        Walk::overmap_leg(game, next, last)
    }
}

impl Walk {
    pub(crate) fn is_chart_walk(&self) -> bool {
        self.trip.is_some()
    }

    pub(crate) fn stop_question(&self) -> Option<&StopQuestion> {
        self.trip.as_ref()?.confirm_stop.as_ref()
    }

    /// Cover the walk before dispatch can clear it or turn a queued stride
    /// into a step. A declined stop resumes this exact leg and itinerary.
    /// The keys are those of `game::handle_key_blocking_activity`, and the
    /// close enemy is that of `game::process_voluntary_act_interrupt`.
    pub(in crate::client) fn interrupt_chart(
        walk: &mut Option<Self>,
        game: &mut Session,
        cmd: &Command,
    ) -> Option<Reply> {
        let route = walk.as_mut()?;
        let trip = route.trip.as_mut()?;
        if trip.reading.is_some() {
            // The keys belong to the window. A late one of the walk has no use.
            let late = matches!(
                cmd,
                Command::Stride {} | Command::StrideAhead {} | Command::Walk {} | Command::Stop {}
            );
            return late.then_some(Reply::Ignored);
        }
        if let Some(serial) = trip.confirm_stop.as_ref().map(|asked| asked.serial) {
            let stop = match *cmd {
                Command::Quit {} => return None,
                Command::AnswerStop { serial: id, yes } if id == serial => yes,
                Command::Press {
                    key: Input::Char('Y'),
                } => true,
                Command::Press {
                    key: Input::Char('N') | Input::Esc | Input::Enter,
                }
                | Command::Back {} => false,
                _ => return Some(Reply::Ignored),
            };
            if stop {
                *walk = None;
                game.observe_message(Message::new(
                    Tone::Warn,
                    "자동 이동 취소됨.",
                    "Auto-move canceled.",
                ));
            } else {
                trip.confirm_stop = None;
                route.due = Some(Instant::now());
            }
            return Some(Reply::Done);
        }
        let mut ask = |game: &mut Session, ko: &str, en: &str| {
            game.map_travel.dismiss();
            trip.confirm_stop = Some(StopQuestion::new(game.map_travel.serial, ko, en));
            route.due = None;
            Some(Reply::Done)
        };
        match cmd {
            // The main menu key and the pause key.
            Command::Stop {}
            | Command::Back {}
            | Command::Press {
                key: Input::Esc | Input::Char('.' | '5'),
            }
            | Command::Key { key: '.' | '5' } => ask(game, "확인:", "Confirm:"),
            Command::Stride {} | Command::StrideAhead {}
                if game.mode == Mode::Move && game.question.is_none() =>
            {
                let known = Vigil::new(game);
                let news = trip.known.news(&known, game);
                trip.known = known;
                if let Some(news) = news {
                    return ask(game, news.text(Language::Ko), news.text(Language::En));
                }
                let now = game.mission.world.elapsed_moves();
                if trip.warned == Some(now) {
                    return None;
                }
                let enemy = close_threat(game)?;
                trip.warned = Some(now);
                ask(game, enemy.text(Language::Ko), enemy.text(Language::En))
            }
            // A repeated W or departure answer can arrive after the map closes.
            Command::MapNote { action, .. } if action.is_travel() => Some(Reply::Ignored),
            Command::Stride {} | Command::StrideAhead {} => None,
            cmd => ignored(game, cmd).then_some(Reply::Ignored),
        }
    }

    /// The route, unless a window covers it that the player reads meanwhile.
    pub(crate) fn shown(walk: Option<&Self>) -> Option<&Self> {
        let reading = |walk: &Self| walk.trip.as_ref().is_some_and(|t| t.reading.is_some());
        walk.filter(|walk| !reading(walk))
    }

    /// Take a trip off the desk for a command that opens such a window or
    /// belongs to it. Files and the end of the game end a trip, as any other
    /// command does.
    pub(in crate::client) fn put_aside(
        walk: &mut Option<Self>,
        game: &Session,
        cmd: &Command,
    ) -> Option<Self> {
        let trip = walk.as_ref()?.trip.as_ref()?;
        let moves = game.mode == Mode::Move && game.question.is_none();
        let ends = matches!(
            cmd,
            Command::Walk {}
                | Command::Stride {}
                | Command::Stop {}
                | Command::Save {}
                | Command::SaveQuit {}
                | Command::Load {}
                | Command::Slot { .. }
                | Command::Restart {}
                | Command::Quit {}
        );
        let kept = !ends && (trip.reading.is_some() || moves && !ignored(game, cmd));
        kept.then(|| walk.take()).flatten()
    }

    /// Go on with the trip once the window is closed. Another window, a
    /// question or a turn that passed ends it.
    pub(in crate::client) fn take_up(mut self, game: &Session) -> Option<Self> {
        let now = game.mission.world.elapsed_moves();
        let trip = self.trip.as_mut()?;
        if *trip.reading.get_or_insert(now) != now {
            return None;
        }
        if reads(game) {
            self.due = None;
            return Some(self);
        }
        let free = game.mode == Mode::Move && game.panel().is_none() && game.question.is_none();
        trip.reading = None;
        self.due = Some(Instant::now());
        free.then_some(self)
    }

    /// The cursor, route revision and current map must still agree at each
    /// stage. Neither the preview nor answering the question costs a turn.
    pub(crate) fn request_travel(
        game: &mut Session,
        at: [i32; 3],
        action: NoteAction,
    ) -> Result<Option<Self>> {
        let (serial, answer) = match action {
            NoteAction::Travel { serial } => (serial, None),
            NoteAction::TravelAnswer { serial, yes } => (serial, Some(yes)),
            _ => anyhow::bail!("expected map travel"),
        };
        let travel = &game.map_travel;
        ensure!(
            serial == travel.serial && travel.confirm == answer.is_some(),
            "travel question changed"
        );
        if answer.is_some() {
            ensure!(travel.path.last() == Some(&at), "destination changed");
        }
        if answer == Some(false) {
            game.map_travel.dismiss();
            return Ok(None);
        }
        let path = scenario_route(game, at).unwrap_or_default();
        let marked = at != game.overmap_player() && game.map_notes.is_dangerous(at);
        let load = game.mission.world.load();
        let overburdened = load.weight_mg > load.capacity_mg;
        let travel = &mut game.map_travel;
        let same = !path.is_empty() && path == travel.path && travel.error.is_none();
        let weight_changed = travel.confirm && overburdened != travel.overburdened;
        travel.dismiss();
        travel.error = path.is_empty().then_some(if marked {
            TravelError::Dangerous
        } else {
            TravelError::Unreachable
        });
        if !same {
            // An invalidated preview must be inspected again, even if the
            // alternative path ends on the same tile as the old one.
            travel.path = path;
            return Ok(None);
        }
        if answer.is_none() || weight_changed {
            travel.confirm = true;
            travel.overburdened = overburdened;
            return Ok(None);
        }
        let mut trip = Box::new(Itinerary {
            remaining: path.into(),
            distance: u16::MAX,
            confirm_stop: None,
            warned: None,
            known: Vigil::new(game),
            reading: None,
        });
        // A refused leg must return to the same cursor, with the map open.
        game.mode = Mode::Move;
        let safe = game.safe_mode.threat(&game.mission).is_none();
        let Some(mut walk) = safe.then(|| trip.leg(game)).flatten() else {
            game.mode = Mode::Overmap;
            game.map_travel.error = Some(TravelError::Blocked);
            return Ok(None);
        };
        game.cancel();
        game.map_travel.clear();
        game.start_walking()?;
        walk.trip = Some(trip);
        walk.due = Some(Instant::now());
        Ok(Some(walk))
    }

    /// The normal walk has already checked the outcome, damage and window
    /// translation. Also verify a local stride, including opening a door
    /// without entering it. Leave the trip attached on an unexpected stop
    /// so the client can explain that the destination was not reached.
    pub(super) fn advance_chart(&mut self, game: &Session, dir: Direction, step: Point) -> bool {
        let world = &game.mission.world;
        if self.window.is_none() {
            let expected = if matches!(game.mission.last, Some((Outcome::Opened, _))) {
                world.player().neighbor(dir)
            } else {
                Some(world.player())
            };
            if expected != Some(step) {
                return false;
            }
        }
        // The next stride asks about an enemy or a wound. Safe mode or a hold
        // refuses that stride if the answer is No, as in BN.
        if cannot_walk(game).is_some_and(|stop| stop != RouteStop::Restrained)
            || danger(&game.mission, world.player()).is_some_and(|stop| stop != RouteStop::Enemy)
        {
            return false;
        }
        if !self.steps.is_empty() {
            return !self.targets_local(world.player());
        }
        if !self.targets_local(world.player()) {
            return false;
        }
        let trip = self.trip.as_mut().expect("chart walk");
        let next = trip.remaining[0];
        if trip.remaining.len() == 1 {
            if Self::overmap_arrived(game, next) {
                self.trip = None;
                return false;
            }
        } else if game.overmap_player() == next {
            trip.remaining.pop_front();
            trip.distance = u16::MAX;
        }
        let Some(mut leg) = trip.leg(game) else {
            return false;
        };
        leg.due = self.due;
        leg.trip = self.trip.take();
        *self = leg;
        true
    }
}
