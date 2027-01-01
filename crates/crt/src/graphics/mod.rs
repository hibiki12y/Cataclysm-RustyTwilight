//! Optional SDL frontend. Session remains the single owner of the game,
//! including replay recording, action costs and checkpoint boundaries.

mod atlas;
mod audio;
mod draw;
mod projection;
mod soundpack;
use projection::{map_rect, Projection, Viewport};
mod settings;
mod terrain;
pub(crate) mod title;

/// The three alternate slots have their own primary and backup paths.
pub(crate) fn protect_slots(
    manual: &Path,
    import: Option<&Path>,
    mods: Option<&Path>,
) -> Result<()> {
    for path in Slots::new(manual).paths.iter().skip(1) {
        crate::checkpoint::protect_inputs(path, import, mods)?;
    }
    Ok(())
}

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use crt_core::Point;
use sdl2::{
    event::{Event, WindowEvent},
    keyboard::{Keycode, Mod},
    mouse::MouseButton,
    render::BlendMode,
};

use crate::{
    client::{
        self, keys,
        slots::{Slots, Storage},
        status::{status, Status},
        walk::Walk,
        Button, Desk, Input, Refused, Reply,
    },
    compat::Notice,
    controls::{panels::Said, Mode, Session},
    translate::{Languages, Locale, LOCALES},
    view::{snapshot::Snapshot, Language, View},
};
use audio::Audio;
use draw::{Display, HEIGHT, WIDTH};
pub(crate) use settings::TILESETS;
use settings::{key_char, Settings, ZOOMS};
use terrain::Look;

/// What a button of this window does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Command {
    /// The snapshot says what to send, so a new list needs no new button.
    Send(client::Command),
    Walk,
    Stop,
    Back,
    Save,
    Load,
    Slots,
    Select(usize),
    Actions,
    Settings,
    /// Open the main menu or move its cursor.
    Menu(usize),
    Language,
    /// Move the cursor of the language page.
    Browse(usize),
    /// Choose the language with this index in the list.
    Speak(usize),
    Tiles,
    Zoom(i32),
    Center,
    ToggleCamera,
    Music,
    Sounds,
    Volume(i32),
    Motion,
    Rebind(usize),
    Defaults,
}

/// An event either asks something of the game or changes only this window.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Request {
    Game(client::Command),
    Window(Command),
}

/// The open text field takes every letter, so the input method is on.
fn composing(game: &Session) -> bool {
    game.mobility.pet_name.is_some()
        || game.text_field().is_some()
        || game.community.trade_query().is_some()
}

/// Physical keys only. Their meaning comes from the shared table in client/keys.rs.
fn input(key: Keycode, modifiers: Mod) -> Option<Input> {
    Some(match key {
        Keycode::UP => Input::Up,
        Keycode::DOWN => Input::Down,
        Keycode::LEFT => Input::Left,
        Keycode::RIGHT => Input::Right,
        Keycode::RETURN | Keycode::KP_ENTER => Input::Enter,
        Keycode::ESCAPE => Input::Esc,
        Keycode::BACKSPACE => Input::Backspace,
        Keycode::PAGEUP => Input::PageUp,
        Keycode::PAGEDOWN => Input::PageDown,
        Keycode::HOME => Input::Home,
        Keycode::END => Input::End,
        _ => Input::Char(key_char(key, modifiers)?),
    })
}

/// Shift alone is no answer, because it is part of a capital Y. With Ctrl,
/// Alt or the system key held, Y is another key and cancels.
fn answer(key: Keycode, modifiers: Mod) -> Option<client::Command> {
    use Keycode as K;
    if matches!(
        key,
        K::LSHIFT
            | K::RSHIFT
            | K::LCTRL
            | K::RCTRL
            | K::LALT
            | K::RALT
            | K::LGUI
            | K::RGUI
            | K::MODE
            | K::CAPSLOCK
            | K::NUMLOCKCLEAR
    ) {
        return None;
    }
    let held =
        Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LALTMOD | Mod::RALTMOD | Mod::LGUIMOD | Mod::RGUIMOD;
    let key = input(key, modifiers).filter(|_| !modifiers.intersects(held));
    Some(keys::answer(key))
}

#[derive(Default)]
struct Camera {
    anchor: Option<Point>,
    pan: (i32, i32),
    drag: Option<(i32, i32)>,
    motion: Option<(Instant, i32, i32)>,
}

impl Camera {
    fn track(&mut self, from: Point, to: Point, settings: &Settings) {
        if from == to {
            return;
        }
        if settings.fixed_camera {
            self.anchor.get_or_insert(from);
        } else {
            self.pan = (0, 0);
        }
        let dx = i32::from(to.x) - i32::from(from.x);
        let dy = i32::from(to.y) - i32::from(from.y);
        self.motion =
            (settings.animate && dx.abs().max(dy.abs()) <= 2).then(|| (Instant::now(), dx, dy));
    }

    fn pixels(&self, projection: Projection, zoom: i32) -> (i32, i32) {
        let Some((when, dx, dy)) = self.motion else {
            return (0, 0);
        };
        let progress = (when.elapsed().as_secs_f32() / 0.135).min(1.);
        let (dx, dy) = projection.offset(zoom, dx, dy);
        let left = (1. - progress).powi(2);
        (
            (dx as f32 * left).round() as i32,
            (dy as f32 * left).round() as i32,
        )
    }
}

/// --lang, else the saved choice, else Korean.
fn initial(chosen: Option<&'static Locale>, prefs: &Settings) -> &'static Locale {
    chosen
        .or_else(|| prefs.language.as_deref().and_then(Locale::named))
        .unwrap_or_else(|| Language::default().locale())
}

fn notice_line(notices: &[Notice], language: Language) -> Option<String> {
    let lines = notices.iter().map(|n| n.text(language));
    let line = lines.collect::<Vec<_>>().join("  ");
    (!line.is_empty()).then_some(line)
}

struct Client {
    prefs: Settings,
    path: Option<PathBuf>,
    language: Language,
    languages: Languages,
    /// The cursor of the open language page.
    tongue: Option<usize>,
    /// The cursor of the open main menu.
    menu: Option<usize>,
    camera: Camera,
    cursor: (i32, i32),
    settings: bool,
    slots: Slots,
    page: usize,
    walk: Option<Walk>,
    binding: Option<usize>,
    /// The key that answered a question. It does nothing until it is pressed
    /// again, so a held arrow cannot go on as a walk.
    answered: Option<Keycode>,
    audio: Option<Audio>,
    sound_cursor: client::sounds::SoundCursor,
    error: Option<String>,
}

impl Client {
    fn new(
        sdl: &sdl2::Sdl,
        root: &Path,
        mut languages: Languages,
        locale: Option<&'static Locale>,
        manual: &Path,
    ) -> Self {
        let path = Settings::path();
        let prefs = Settings::read(path.as_deref());
        let (language, notices) = languages.open(initial(locale, &prefs));
        let audio = Audio::open(sdl, root, prefs.soundpack.as_deref())
            .map_err(|e| eprintln!("SDL audio unavailable: {e}"))
            .ok();
        if let Some(audio) = &audio {
            audio.update(&prefs);
        }
        Self {
            prefs,
            path,
            language,
            languages,
            tongue: None,
            menu: None,
            camera: Camera::default(),
            cursor: (-1, -1),
            settings: false,
            slots: Slots::new(manual),
            page: 0,
            walk: None,
            binding: None,
            answered: None,
            audio,
            sound_cursor: client::sounds::SoundCursor::default(),
            error: notice_line(&notices, language),
        }
    }

    /// Whether the next turn of a car that drives itself may pass now.
    fn drives(&self, session: &Session) -> bool {
        session.autodriving().is_some()
            && session.question.is_none()
            && !self.settings
            && self.tongue.is_none()
            && self.menu.is_none()
            && self.slots.selected.is_none()
    }

    fn persist(&mut self) {
        if let Some(audio) = &self.audio {
            audio.update(&self.prefs);
        }
        if let Err(err) = self.prefs.save(self.path.as_deref()) {
            eprintln!("settings save error: {err:#}");
            self.error = Some(
                self.language
                    .text("설정을 저장할 수 없습니다.", "Cannot save settings.")
                    .into(),
            );
        }
    }

    /// Read the language, keep the choice and close the page. The caller
    /// saves the settings.
    fn speak(&mut self, index: usize) {
        let Some(locale) = LOCALES.get(index) else {
            return;
        };
        let (language, notices) = self.languages.open(locale);
        self.language = language;
        self.prefs.language = Some(locale.id.to_owned());
        self.error = notice_line(&notices, language);
        self.tongue = None;
    }

    fn status(&self, last: Option<&Reply>) -> Status {
        status(&self.slots, self.walk.as_ref(), last)
    }

    /// Buttons share one table with the other clients except for the
    /// settings page, the camera and the sound of this window.
    fn request(&self, cmd: Command) -> Request {
        let slot = |index: usize| client::Command::Slot {
            index: u8::try_from(index).ok(),
        };
        Request::Game(match cmd {
            Command::Back if self.tongue.is_some() || self.menu.is_some() => {
                return Request::Window(cmd)
            }
            Command::Back
                if self.slots.selected.is_none() && (self.binding.is_some() || self.settings) =>
            {
                return Request::Window(cmd)
            }
            Command::Send(cmd) => cmd,
            Command::Walk => client::Command::Walk {},
            Command::Stop => client::Command::Stop {},
            Command::Back => client::Command::Back {},
            Command::Save => client::Command::Save {},
            Command::Load => client::Command::Load {},
            Command::Slots => slot(self.slots.active),
            Command::Select(index) => slot(index),
            Command::Actions
            | Command::Settings
            | Command::Menu(_)
            | Command::Language
            | Command::Browse(_)
            | Command::Speak(_)
            | Command::Tiles
            | Command::Zoom(_)
            | Command::Center
            | Command::ToggleCamera
            | Command::Music
            | Command::Sounds
            | Command::Volume(_)
            | Command::Motion
            | Command::Rebind(_)
            | Command::Defaults => return Request::Window(cmd),
        })
    }

    fn keyboard(&mut self, key: Keycode, modifiers: Mod, session: &Session) -> Option<Request> {
        use Command::*;
        if key == Keycode::C && modifiers.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD) {
            return Some(Request::Game(client::Command::Quit {}));
        }
        if session.question.is_some() {
            return answer(key, modifiers).map(Request::Game);
        }
        if key == Keycode::ESCAPE {
            return Some(self.request(Back));
        }
        if let Some(cursor) = self.tongue {
            let last = LOCALES.len() - 1;
            let cursor = match key {
                Keycode::UP => cursor.saturating_sub(1),
                Keycode::DOWN => (cursor + 1).min(last),
                Keycode::LEFT => cursor.checked_sub(7).unwrap_or(cursor),
                Keycode::RIGHT if cursor + 7 <= last => cursor + 7,
                Keycode::RIGHT => cursor,
                Keycode::RETURN | Keycode::KP_ENTER => return Some(Request::Window(Speak(cursor))),
                Keycode::F2 => return Some(Request::Window(Language)),
                _ => return None,
            };
            return Some(Request::Window(Browse(cursor)));
        }
        if let Some(cursor) = self.menu {
            let entries = main_menu(self.language);
            let last = entries.len() - 1;
            let cursor = match key {
                Keycode::UP => cursor.checked_sub(1).unwrap_or(last),
                Keycode::DOWN => (cursor + 1) % entries.len(),
                Keycode::RETURN | Keycode::KP_ENTER => {
                    return Some(self.request(entries[cursor].pick.clone()))
                }
                Keycode::Q => return Some(Request::Game(client::Command::Quit {})),
                _ => {
                    let entry = entries.iter().find(|entry| entry.key == Some(key))?;
                    return Some(self.request(entry.pick.clone()));
                }
            };
            return Some(Request::Window(Menu(cursor)));
        }
        let press = |key| Some(Request::Game(client::Command::Press { key }));
        if crate::client::walk::Walk::shown(self.walk.as_ref()).is_some()
            && matches!(key, Keycode::RETURN | Keycode::KP_ENTER | Keycode::SPACE)
        {
            return press(input(key, modifiers)?);
        }
        if let Some(index) = self.binding {
            if key.into_i32() < 128
                && key_char(key, modifiers).is_some_and(|ch| self.prefs.bind(index, ch))
            {
                self.binding = None;
                self.error = None;
                self.persist();
            } else {
                self.error = Some(
                    self.language
                        .text("이 키는 지정할 수 없습니다.", "This key is reserved.")
                        .into(),
                );
            }
            return None;
        }
        if self.slots.selected.is_some() {
            return match key {
                Keycode::F2 => Some(Request::Window(Language)),
                Keycode::F3 => Some(self.request(Back)),
                _ => press(input(key, modifiers)?),
            };
        }
        match key {
            Keycode::F4 if !self.settings => return Some(Request::Window(Actions)),
            Keycode::F3 if !self.settings => return Some(self.request(Slots)),
            Keycode::F1
                if !self.settings
                    && session.mode == Mode::Tactics
                    && session.tactics.page == crate::controls::TacticsPage::Styles =>
            {
                return press(Input::Char('i'));
            }
            Keycode::F1 => return Some(Request::Window(Settings)),
            Keycode::F2 => return Some(Request::Window(Language)),
            Keycode::HOME => return Some(Request::Window(Center)),
            Keycode::F5 => return Some(Request::Window(ToggleCamera)),
            Keycode::F6 => return Some(Request::Window(Tiles)),
            Keycode::TAB if !self.settings && session.mode == Mode::Community => {
                let backwards = modifiers.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
                return keys::trade_tab(session, backwards).map(Request::Game);
            }
            // Page the trade list or its open item description, not the map.
            Keycode::PAGEUP | Keycode::PAGEDOWN if !self.settings && session.trade_window() => {}
            Keycode::PAGEUP => return Some(Request::Window(Zoom(1))),
            Keycode::PAGEDOWN => return Some(Request::Window(Zoom(-1))),
            _ => {}
        }
        if self.settings {
            return None;
        }
        // SDL sends composed Unicode once in TextInput. Handle only
        // editing controls here so letters never arrive twice.
        if composing(session)
            && !matches!(
                key,
                Keycode::RETURN | Keycode::KP_ENTER | Keycode::BACKSPACE
            )
        {
            return None;
        }
        let mut cmd = keys::translate(input(key, modifiers)?, session)?;
        // Remapping applies to printable keys on the map, after P, Q and R.
        if let client::Command::Key { key: ch } = &mut cmd {
            if session.mode == Mode::Move
                && !session.start_menu_visible()
                && session.stair_push.is_none()
                && session.stair_one_way.is_none()
                && session.theft.is_none()
                && key.into_i32() < 128
            {
                *ch = self.prefs.mapping(*ch);
            }
        }
        Some(Request::Game(cmd))
    }

    /// False ends the game.
    fn handle<'a>(
        &mut self,
        request: Request,
        game: &mut Session<'a>,
        storage: &mut Storage<'a, '_>,
        shown: &mut Snapshot,
    ) -> bool {
        // Whatever is chosen, the main menu closes.
        self.menu = None;
        match request {
            Request::Window(cmd) => {
                let spoken = matches!(cmd, Command::Speak(_));
                self.adjust(cmd, game);
                // Most of these end a route, and they remove the message.
                let status = self.status(None);
                if spoken {
                    *shown = Snapshot::new(game, status, self.language);
                } else {
                    shown.status = status;
                }
            }
            Request::Game(cmd) => match self.send(cmd, game, storage) {
                Reply::Quit => return false,
                Reply::Ignored => {}
                Reply::Menu => self.menu = Some(0),
                reply => {
                    *shown = Snapshot::new(game, self.status(Some(&reply)), self.language);
                    let cues = self.sound_cursor.take(&shown.heard);
                    if let Some(audio) = self.audio.as_mut() {
                        audio.play_heard(&self.prefs, cues, shown.heard.action);
                    }
                }
            },
        }
        true
    }

    /// Pass one command to the game, then follow the survivor with the
    /// camera and play a sound for the result.
    fn send<'a>(
        &mut self,
        cmd: client::Command,
        game: &mut Session<'a>,
        storage: &mut Storage<'a, '_>,
    ) -> Reply {
        let from = client::place(game);
        let before = (game.mode, game.vehicle.input, game.editing());
        let load = cmd == client::Command::Load {};
        let restart = cmd == client::Command::Answer { yes: true };
        let secondary = matches!(
            cmd,
            client::Command::Click {
                button: Button::Secondary,
                ..
            }
        );
        let desk = Desk {
            slots: &mut self.slots,
            walk: &mut self.walk,
            storage,
        };
        let reply = crate::translate::Tongue::with_message_korean(self.language, || {
            client::apply_window(cmd, game, desk)
        });
        let mut silent = false;
        match &reply {
            Reply::Quit | Reply::Menu => return reply,
            Reply::Ignored => {
                if secondary {
                    self.adjust(Command::Center, game);
                }
                return reply;
            }
            Reply::Done | Reply::Unsaved | Reply::Confirm => self.error = None,
            Reply::Refused(refusal) => {
                silent = refusal.kind == Refused::WalkStopped;
                let tr = |ko, en| self.language.text(ko, en);
                self.error = Some(match (refusal.kind, self.language) {
                    (
                        Refused::Unreachable
                        | Refused::WalkStopped
                        | Refused::Gone
                        | Refused::NothingToGrab
                        | Refused::NoVehicleToGrab
                        | Refused::NoWayDown
                        | Refused::NoWayUp
                        | Refused::ReadOnly,
                        language,
                    ) => View {
                        language,
                        color: false,
                    }
                    .refusal(refusal.kind)
                    .1
                    .trim_start()
                    .to_owned(),
                    (Refused::Slot, _) => {
                        eprintln!("slot error: {:#}", refusal.detail);
                        tr(
                            "슬롯을 열거나 저장할 수 없습니다.",
                            "Cannot open or save the slot.",
                        )
                        .into()
                    }
                    (Refused::NotNow | Refused::Text, language) => {
                        match refusal.detail.downcast_ref::<Said>() {
                            // The game has words for this one.
                            Some(Said(answer)) => answer.text(language).into(),
                            None => {
                                eprintln!("refused ({:?}): {:#}", refusal.kind, refusal.detail);
                                language
                                    .text(
                                        "지금은 이 조작을 할 수 없습니다.",
                                        "Cannot do that right now.",
                                    )
                                    .into()
                            }
                        }
                    }
                });
            }
        }
        let to = client::place(game);
        let done = matches!(reply, Reply::Done | Reply::Unsaved);
        if done && (load || restart) || from.zone != to.zone {
            self.camera = Camera::default();
        } else {
            self.camera.track(from.player, to.player, &self.prefs);
        }
        if load || before != (game.mode, game.vehicle.input, game.editing()) {
            self.page = 0;
        }
        if let Some(audio) = self.audio.as_ref().filter(|_| !silent) {
            audio.cue(&self.prefs, accepted(&reply));
        }
        reply
    }

    /// Settings, camera and sound. The game does not notice any of these.
    fn adjust(&mut self, cmd: Command, game: &Session) {
        self.error = None;
        let prior = self.prefs.clone();
        if !matches!(cmd, Command::Zoom(_)) {
            self.walk = None;
        }
        match cmd {
            Command::Back if self.tongue.is_some() => self.tongue = None,
            Command::Back if self.binding.is_some() => self.binding = None,
            Command::Back => self.settings = false,
            Command::Menu(cursor) => self.menu = Some(cursor),
            Command::Settings => {
                self.settings = !self.settings;
                self.binding = None;
            }
            Command::Language => {
                let open = self.tongue.is_none();
                self.tongue = open.then(|| self.language.locale().index());
            }
            Command::Browse(cursor) => self.tongue = self.tongue.map(|_| cursor),
            Command::Speak(index) => self.speak(index),
            Command::Zoom(delta) => {
                let old = ZOOMS[self.prefs.zoom] as i32;
                self.prefs.zoom_by(delta);
                let new = ZOOMS[self.prefs.zoom] as i32;
                self.camera.pan =
                    Projection::Square.reproject_pan(self.camera.pan, old, Projection::Square, new);
            }
            Command::ToggleCamera => {
                self.prefs.fixed_camera = !self.prefs.fixed_camera;
                self.camera = Camera::default();
                if self.prefs.fixed_camera {
                    let place = client::place(game);
                    self.camera.anchor = Some(place.focus.unwrap_or(place.player));
                }
            }
            Command::Center => self.camera = Camera::default(),
            Command::Tiles => self.prefs.tiles = (self.prefs.tiles + 1) % TILESETS.len(),
            Command::Music => self.prefs.music = !self.prefs.music,
            Command::Sounds => self.prefs.sounds = !self.prefs.sounds,
            Command::Motion => {
                self.prefs.animate = !self.prefs.animate;
                self.camera.motion = None;
            }
            Command::Volume(step) => {
                self.prefs.volume = (i32::from(self.prefs.volume) + step).clamp(0, 100) as u8
            }
            Command::Rebind(index) => self.binding = Some(index),
            Command::Defaults => {
                let language = self.prefs.language.take();
                self.prefs = Settings::default();
                self.prefs.language = language;
                self.camera = Camera::default();
                self.binding = None;
            }
            Command::Actions => self.page = self.page.wrapping_add(1),
            Command::Send(_)
            | Command::Walk
            | Command::Stop
            | Command::Save
            | Command::Load
            | Command::Slots
            | Command::Select(_) => unreachable!("request sends these to the game"),
        }
        if prior != self.prefs {
            self.persist();
        }
        if let Some(audio) = &self.audio {
            audio.cue(&self.prefs, true);
        }
    }

    /// The map square under the pointer, unless a button or page covers it.
    fn square(&self, point: (i32, i32), shown: &Snapshot, display: &Display) -> Option<Point> {
        let covered = self.settings
            || self.tongue.is_some()
            || self.menu.is_some()
            || shown.status.slots.selected.is_some()
            || !shown.map
            || display.buttons.iter().any(|(r, _)| r.contains_point(point));
        (!covered).then(|| display.map_tile(point))?
    }

    fn click(at: Point, button: Button) -> Request {
        Request::Game(client::Command::Click {
            x: at.x,
            y: at.y,
            button,
        })
    }

    /// Only movement and Backspace repeat while they are held.
    fn key_down(
        &mut self,
        key: Keycode,
        modifiers: Mod,
        repeat: bool,
        session: &Session,
    ) -> Option<Request> {
        let asked = session.question.is_some();
        let repeats = matches!(
            key,
            Keycode::UP | Keycode::DOWN | Keycode::LEFT | Keycode::RIGHT | Keycode::BACKSPACE
        );
        if repeat && (asked || self.answered == Some(key) || !repeats) {
            return None;
        }
        if !repeat {
            self.answered = asked.then_some(key);
        }
        self.keyboard(key, modifiers, session)
    }

    fn event(
        &mut self,
        event: Event,
        session: &Session,
        shown: &Snapshot,
        display: &Display,
    ) -> Option<Request> {
        match event {
            Event::Quit { .. }
            | Event::Window {
                win_event: WindowEvent::Close,
                ..
            } => Some(Request::Game(client::Command::Quit {})),
            Event::KeyDown {
                keycode: Some(k),
                keymod,
                repeat,
                ..
            } => self.key_down(k, keymod, repeat, session),
            Event::MouseWheel { .. }
                if shown.question.is_some() || self.tongue.is_some() || self.menu.is_some() =>
            {
                None
            }
            Event::MouseButtonDown {
                mouse_btn, x, y, ..
            } if shown.question.is_some() => {
                self.cursor = (x, y);
                let button = display
                    .buttons
                    .iter()
                    .find(|(r, _)| mouse_btn == MouseButton::Left && r.contains_point((x, y)));
                Some(
                    button.map_or(Request::Game(keys::answer(None)), |(_, cmd)| {
                        self.request(cmd.clone())
                    }),
                )
            }
            Event::MouseWheel { y, .. } if self.slots.selected.is_some() => {
                Some(self.request(Command::Select(self.slots.neighbor(-y.signum()))))
            }
            Event::MouseWheel { y, .. } if !self.settings && shown.map => {
                Some(Request::Window(Command::Zoom(y)))
            }
            Event::MouseWheel { y, .. } if !self.settings && shown.scrollable => {
                let rows = if y > 0 { -1 } else { 1 };
                Some(Request::Game(client::Command::Scroll { rows }))
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => {
                self.cursor = (x, y);
                let button = display.buttons.iter().rev();
                if let Some((_, cmd)) = button.clone().find(|(r, _)| r.contains_point((x, y))) {
                    return Some(self.request(cmd.clone()));
                }
                let at = self.square((x, y), shown, display)?;
                Some(Self::click(at, Button::Primary))
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Right,
                x,
                y,
                ..
            } => {
                self.cursor = (x, y);
                if crate::client::walk::Walk::shown(self.walk.as_ref()).is_some() {
                    return Some(self.request(Command::Stop));
                }
                if self.settings
                    || self.tongue.is_some()
                    || self.menu.is_some()
                    || self.slots.selected.is_some()
                    || session.mode != Mode::Move
                    || session.stair_push.is_some()
                    || session.stair_one_way.is_some()
                    || session.theft.is_some()
                {
                    return Some(self.request(Command::Back));
                }
                if !map_rect().contains_point((x, y))
                    || display
                        .buttons
                        .iter()
                        .any(|(r, _)| r.contains_point((x, y)))
                {
                    return None;
                }
                Some(
                    self.square((x, y), shown, display)
                        .map_or(Request::Window(Command::Center), |at| {
                            Self::click(at, Button::Secondary)
                        }),
                )
            }
            Event::Window {
                win_event: WindowEvent::FocusLost | WindowEvent::Minimized,
                ..
            } => {
                self.camera.drag = None;
                let walks = crate::client::walk::Walk::shown(self.walk.as_ref()).is_some();
                walks.then(|| self.request(Command::Stop))
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Middle,
                x,
                y,
                ..
            } => {
                if !self.settings
                    && self.tongue.is_none()
                    && self.menu.is_none()
                    && self.slots.selected.is_none()
                    && shown.map
                    && map_rect().contains_point((x, y))
                    && !display
                        .buttons
                        .iter()
                        .any(|(r, _)| r.contains_point((x, y)))
                {
                    self.camera.drag = Some((x, y));
                }
                None
            }
            Event::MouseButtonUp {
                mouse_btn: MouseButton::Middle,
                ..
            } => {
                self.camera.drag = None;
                None
            }
            Event::MouseMotion { x, y, .. } => {
                self.cursor = (x, y);
                if let Some((prev_x, prev_y)) = self.camera.drag {
                    let (px, py) = self.camera.pan;
                    self.camera.pan = (
                        (px + x - prev_x).clamp(-65536, 65536),
                        (py + y - prev_y).clamp(-65536, 65536),
                    );
                    self.camera.drag = Some((x, y));
                }
                None
            }
            _ => None,
        }
    }
}

fn asset_root(data: &Path) -> Result<PathBuf> {
    [
        data.parent().and_then(Path::parent),
        data.parent(),
        Some(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.join("gfx").is_dir() && p.join("data/font/unifont.ttf").is_file())
    .map(Path::to_path_buf)
    .context("cannot find BN gfx/ and data/font/ beside the data directory")
}

pub(crate) fn play<'a>(
    session: &mut Session<'a>,
    languages: Languages,
    locale: Option<&'static Locale>,
    storage: &mut Storage<'a, '_>,
) -> Result<()> {
    let slot = storage.manual;
    with_window(slot.data_dir, languages, locale, slot.path, |window| {
        window.play(session, storage)
    })
}

struct Window<'a, 'tex, 'ttf> {
    client: &'a mut Client,
    display: &'a mut Display<'tex, 'ttf>,
    events: &'a mut sdl2::EventPump,
    root: &'a Path,
}

fn with_window(
    data_dir: &Path,
    languages: Languages,
    locale: Option<&'static Locale>,
    manual: &Path,
    run: impl FnOnce(&mut Window) -> Result<()>,
) -> Result<()> {
    let root = asset_root(data_dir)?;
    let sdl = sdl2::init().map_err(anyhow::Error::msg)?;
    let video = sdl.video().map_err(anyhow::Error::msg)?;
    let _image = sdl2::image::init(sdl2::image::InitFlag::PNG).map_err(anyhow::Error::msg)?;
    let fonts = sdl2::ttf::init()?;
    // A fractional downscale with nearest sampling can erase entire rows
    // of thin Hangul strokes when the window is reduced to 800 × 500.
    sdl2::hint::set("SDL_RENDER_SCALE_QUALITY", "linear");
    let mut window = video
        .window(crate::NAME, WIDTH, HEIGHT)
        .position_centered()
        .resizable()
        .build()?;
    window.set_minimum_size(800, 500)?;
    let mut canvas = window.into_canvas().build()?;
    canvas.set_logical_size(WIDTH, HEIGHT)?;
    canvas.set_blend_mode(BlendMode::Blend);
    let creator = canvas.texture_creator();
    let mut client = Client::new(&sdl, &root, languages, locale, manual);
    let mut display = Display::new(canvas, &creator, &fonts, &root, client.prefs.tiles)?;
    let mut events = sdl.event_pump().map_err(anyhow::Error::msg)?;
    run(&mut Window {
        client: &mut client,
        display: &mut display,
        events: &mut events,
        root: &root,
    })
}

impl Window<'_, '_, '_> {
    fn play<'a>(&mut self, session: &mut Session<'a>, storage: &mut Storage<'a, '_>) -> Result<()> {
        let Window {
            client,
            display,
            events,
            root,
        } = self;
        let mut shown = Snapshot::new(session, client.status(None), client.language);
        let _ = client.sound_cursor.take(&shown.heard);
        let text_input = display.canvas.window().subsystem().text_input();
        let mut driven = Instant::now();
        loop {
            let covered = client.settings || client.tongue.is_some() || client.menu.is_some();
            let naming = composing(session) && !covered && client.slots.selected.is_none();
            if naming != text_input.is_active() {
                if naming {
                    text_input.start();
                } else {
                    text_input.stop();
                }
            }
            if display.tileset != client.prefs.tiles {
                let previous = display.atlas.projection;
                match display.set_tiles(root, client.prefs.tiles) {
                    Ok(()) => {
                        let width = ZOOMS[client.prefs.zoom] as i32;
                        client.camera.pan = previous.reproject_pan(
                            client.camera.pan,
                            width,
                            display.atlas.projection,
                            width,
                        );
                        client.camera.motion = None;
                    }
                    Err(e) => {
                        eprintln!("tileset load error: {e:#}");
                        client.error = Some(
                            client
                                .language
                                .text("타일셋을 불러올 수 없습니다.", "Cannot load the tileset.")
                                .into(),
                        );
                        client.prefs.tiles = display.tileset;
                        client.persist();
                    }
                }
            }
            paint(session, client, display, &shown)?;
            // A car that drives itself takes the next turn on its own.
            let driving = client.drives(session);
            let walking = client.walk.as_ref().and_then(|walk| walk.due);
            let walking = walking.or_else(|| driving.then(|| driven + DRIVE_STEP));
            let event = if let Some((started, _, _)) = client.camera.motion {
                if started.elapsed() >= Duration::from_millis(135) {
                    client.camera.motion = None;
                }
                events.wait_event_timeout(12)
            } else if let Some(due) = walking {
                events.wait_event_timeout(
                    due.saturating_duration_since(Instant::now())
                        .as_millis()
                        .clamp(1, 28) as u32,
                )
            } else {
                Some(events.wait_event())
            };
            let request = match event {
                Some(Event::TextInput { text, .. }) => {
                    naming.then_some(Request::Game(client::Command::Text { text }))
                }
                Some(event) => client.event(event, session, &shown, display),
                None => None,
            };
            if let Some(request) = request {
                if !client.handle(request, session, storage, &mut shown) {
                    break;
                }
            }
            let due = client.walk.as_ref().and_then(|walk| walk.due);
            let due = due.or_else(|| client.drives(session).then(|| driven + DRIVE_STEP));
            if due.is_some_and(|due| Instant::now() >= due) {
                driven = Instant::now();
                let stride = Request::Game(client::Command::Stride {});
                client.handle(stride, session, storage, &mut shown);
            }
        }
        Ok(())
    }
}

/// The time between two turns of a car that drives itself, as of a walk.
const DRIVE_STEP: Duration = Duration::from_millis(28);

/// Draw the snapshot. The game itself only answers what is on one square.
fn paint(
    session: &Session,
    client: &Client,
    display: &mut Display,
    shown: &Snapshot,
) -> Result<()> {
    let view = View {
        language: client.language,
        color: false,
    };
    let look = Look::new(client, shown, display.atlas.projection, |at| {
        view.inspect(&session.mission, at)
    });
    display.draw(client, shown, &look)
}

/// The sound belongs to this command alone. The notice of an earlier failed
/// save stays on screen, because opening a slot or a route sends no key.
/// A row of the main menu. F1, F2, F3 and P work outside it as well.
struct MenuEntry {
    key: Option<Keycode>,
    label: &'static str,
    pick: Command,
}

/// The menu that BN opens with Esc on the map, with the entries that exist
/// here.
fn main_menu(language: Language) -> [MenuEntry; 5] {
    let entry = |key, label, pick| MenuEntry { key, label, pick };
    let tr = |ko, en| language.text(ko, en);
    [
        entry(
            Some(Keycode::F1),
            tr("F1  설정", "F1  Settings"),
            Command::Settings,
        ),
        entry(
            Some(Keycode::F2),
            tr("F2  언어", "F2  Language"),
            Command::Language,
        ),
        entry(
            Some(Keycode::F3),
            tr("F3  저장 슬롯", "F3  Save slots"),
            Command::Slots,
        ),
        entry(Some(Keycode::P), tr("P  저장", "P  Save"), Command::Save),
        entry(
            None,
            tr("저장하고 종료", "Save and quit"),
            Command::Send(client::Command::SaveQuit {}),
        ),
    ]
}

fn accepted(reply: &Reply) -> bool {
    matches!(reply, Reply::Done | Reply::Confirm)
}

#[cfg(test)]
mod camera_tests {
    use super::*;

    /// A fixed camera retains the first anchor and the drag offset while
    /// following a walk normally recenters the next step on the player.
    #[test]
    fn fixed_and_following_cameras_track_different_origins() {
        let from = Point { x: 8, y: 11 };
        let step = Point { x: 9, y: 11 };
        let to = Point { x: 10, y: 12 };
        let mut prefs = Settings::default();
        prefs.animate = false;
        for fixed in [false, true] {
            prefs.fixed_camera = fixed;
            let mut camera = Camera {
                pan: (12, 34),
                ..Default::default()
            };
            camera.track(from, step, &prefs);
            camera.track(step, to, &prefs);
            assert_eq!(camera.anchor, fixed.then_some(from));
            assert_eq!(camera.pan, if fixed { (12, 34) } else { (0, 0) });
            assert!(camera.motion.is_none());
            let view = Viewport::new(
                Projection::Isometric,
                camera.anchor.unwrap_or(to),
                48,
                camera.pan,
                (0, 0),
                fixed,
            );
            let center = map_rect().center();
            assert_eq!(
                view.pick((center.x + camera.pan.0, center.y + camera.pan.1)),
                Some(if fixed { from } else { to })
            );
        }
    }

    /// Changing tile sets or zoom after panning preserves the map focus.
    /// The animation offset moves the map only in follow mode.
    #[test]
    fn pan_and_animation_respect_both_projections() {
        let focus = Point { x: 11, y: 14 };
        let target = Point { x: 9, y: 17 };
        let c = map_rect().center();
        for from in [Projection::Square, Projection::Isometric] {
            for to in [Projection::Square, Projection::Isometric] {
                for zoom in ZOOMS {
                    let width = zoom as i32;
                    let pan = from.reproject_pan(from.offset(48, 2, -3), 48, to, width);
                    let motion = to.offset(width, 1, 0);
                    for fixed in [false, true] {
                        let v = Viewport::new(to, focus, width, pan, motion, fixed);
                        let (dx, dy) = if fixed { (0, 0) } else { motion };
                        assert_eq!(v.pick((c.x + dx, c.y + dy)), Some(target));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;
    use crate::client::tests::{campaign, encode, Table};
    use crate::controls::transfer::item_row;
    use crate::controls::Notice;
    use crate::mission::CampaignRules;
    use crt_core::TransferPlace;

    /// The state of the window without a window, sound or saved settings.
    pub(in crate::graphics) fn client() -> Client {
        Client {
            prefs: Settings::default(),
            path: None,
            language: Language::Ko,
            languages: Languages::new(Path::new("no/such/data"), None),
            tongue: None,
            menu: None,
            camera: Camera::default(),
            cursor: (-1, -1),
            settings: false,
            slots: Slots::new(Path::new("manual")),
            page: 0,
            walk: None,
            binding: None,
            answered: None,
            audio: None,
            sound_cursor: client::sounds::SoundCursor::default(),
            error: None,
        }
    }

    fn game(cmd: client::Command) -> Option<Request> {
        Some(Request::Game(cmd))
    }

    fn key(key: char) -> Option<Request> {
        game(client::Command::Key { key })
    }

    /// Enter on the map used to send '.', which waits a turn. It must stay
    /// without a meaning here, while it still confirms in a list. The
    /// arrows drive on the vehicle screen as in the terminal.
    #[test]
    fn sdl_keys_use_the_shared_table() {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        for enter in [Keycode::RETURN, Keycode::KP_ENTER] {
            assert_eq!(client.keyboard(enter, Mod::empty(), &session), None);
        }
        let arrows = [Keycode::UP, Keycode::LEFT, Keycode::DOWN, Keycode::RIGHT];
        for mode in [Mode::Move, Mode::Vehicle] {
            session.mode = mode;
            for (code, letter) in arrows.into_iter().zip("wasd".chars()) {
                assert_eq!(client.keyboard(code, Mod::empty(), &session), key(letter));
            }
        }
        session.mode = Mode::Carried;
        let press = |client: &mut Client, code, session: &Session| {
            client.keyboard(code, Mod::empty(), session)
        };
        assert_eq!(press(&mut client, Keycode::RETURN, &session), key('.'));
        assert_eq!(press(&mut client, Keycode::LEFT, &session), None);
        assert_eq!(
            press(&mut client, Keycode::P, &session),
            game(client::Command::Save {})
        );
        assert_eq!(
            press(&mut client, Keycode::R, &session),
            game(client::Command::Restart {})
        );
        assert_eq!(
            press(&mut client, Keycode::F3, &session),
            game(client::Command::Slot { index: Some(0) })
        );
        // A button P of the action list is the letter, not the save key.
        let persuade = Command::Send(client::Command::Key { key: 'p' });
        assert_eq!(Some(client.request(persuade)), key('p'));
        // SDL sends the letters of a pet name as text.
        session.mode = Mode::Mobility;
        session.mobility.pet_name = Some(String::new());
        assert_eq!(press(&mut client, Keycode::P, &session), None);
        assert_eq!(
            press(&mut client, Keycode::BACKSPACE, &session),
            key('\u{8}')
        );
        client.settings = true;
        assert_eq!(
            press(&mut client, Keycode::ESCAPE, &session),
            Some(Request::Window(Command::Back))
        );
        assert_eq!(press(&mut client, Keycode::RETURN, &session), None);
    }

    /// The window has no code for a single list. Its button opens the test
    /// list, the wheel and the arrows move in it, a text field takes letters
    /// from the input method alone, and the cursor on the map uses the keys
    /// of the terminal. A choice that comes too late gets its own message.
    #[test]
    fn a_registered_list_needs_no_code_in_the_window() {
        let mut client = client();
        let mut session = crate::controls::panels::tests::game();
        let mut table = Table::new(&session);
        let actions = Snapshot::new(&session, client.status(None), Language::Ko).actions;
        let button = actions.iter().find(|item| item.label == "시험 목록");
        let open = Command::Send(button.unwrap().pick.clone());
        let Request::Game(cmd) = client.request(open) else {
            panic!("the button belongs to the game");
        };
        table.done(cmd, &mut session);
        assert_eq!(session.mode, Mode::Panel);
        let mut press = |code| client.keyboard(code, Mod::empty(), &session);
        assert_eq!(press(Keycode::DOWN), key('j'));
        assert_eq!(press(Keycode::LEFT), None);
        assert_eq!(press(Keycode::N), key('n'));
        assert_eq!(press(Keycode::RETURN), key('.'));
        while session.panel().unwrap().edit.is_none() {
            let _ = table.send(client::Command::Key { key: 'j' }, &mut session);
            let _ = table.send(client::Command::Key { key: 'n' }, &mut session);
        }
        assert!(composing(&session));
        let mut press = |code| client.keyboard(code, Mod::empty(), &session);
        for code in [Keycode::N, Keycode::Q, Keycode::P, Keycode::SLASH] {
            assert_eq!(press(code), None);
        }
        assert_eq!(press(Keycode::RETURN), key('\n'));
        assert_eq!(press(Keycode::BACKSPACE), key('\u{8}'));
        table.done(client::Command::Back {}, &mut session);
        assert!(!composing(&session));
        table.done(client::Command::Key { key: 'm' }, &mut session);
        let mut press = |code| client.keyboard(code, Mod::empty(), &session);
        assert_eq!(press(Keycode::UP), key('8'));
        assert_eq!(press(Keycode::RETURN), key('.'));

        let late = client::Command::Choose {
            panel: "test-list".into(),
            row: u64::MAX,
            action: 'd',
        };
        table.with_storage(|_, _, storage| {
            let reply = client.send(late, &mut session, storage);
            assert!(matches!(reply, Reply::Refused(_)));
        });
        let text = "목록이 바뀌었습니다. 다시 고르세요.";
        assert_eq!(client.error.as_deref(), Some(text));
    }

    /// Exercise physical SDL keys in a real shelter trade. Paging belongs
    /// to the list or item description and a Korean filter is composed once.
    #[test]
    fn sdl_trade_keys_stay_with_the_open_inventory() {
        let mut client = client();
        let mut session = crate::client::tests::shelter();
        let mut table = Table::new(&session);
        assert_eq!(client.keyboard(Keycode::TAB, Mod::empty(), &session), None);
        assert_eq!(
            client.keyboard(Keycode::PAGEUP, Mod::empty(), &session),
            Some(Request::Window(Command::Zoom(1)))
        );
        table.type_keys("\"b", &mut session);
        assert_eq!(
            client.keyboard(Keycode::TAB, Mod::empty(), &session),
            key(']')
        );
        assert_eq!(
            client.keyboard(Keycode::TAB, Mod::LSHIFTMOD, &session),
            key('[')
        );
        assert_eq!(
            client.keyboard(Keycode::PAGEDOWN, Mod::empty(), &session),
            key('>')
        );
        assert_eq!(
            client.keyboard(Keycode::SEMICOLON, Mod::empty(), &session),
            key(';')
        );
        assert_eq!(
            client.keyboard(Keycode::EQUALS, Mod::empty(), &session),
            key('=')
        );
        table.press(Input::Char('e'), &mut session);
        assert_eq!(client.keyboard(Keycode::TAB, Mod::empty(), &session), None);
        assert_eq!(
            client.keyboard(Keycode::PAGEUP, Mod::empty(), &session),
            key('<')
        );
        table.press(Input::Esc, &mut session);
        table.press(Input::Char('/'), &mut session);
        assert!(composing(&session));
        for code in [Keycode::TAB, Keycode::PAGEDOWN, Keycode::E] {
            assert_eq!(client.keyboard(code, Mod::empty(), &session), None);
        }
        table.done(
            client::Command::Text {
                text: "육포".into(),
            },
            &mut session,
        );
        table.press(Input::Enter, &mut session);
        assert_eq!(session.community.trade_filter(), "육포");
        assert!(!composing(&session));
    }

    /// Assigned keys apply to letters on the map alone. Lists, the arrows
    /// and P, Q and R keep their meaning.
    #[test]
    fn assigned_keys_apply_on_the_map_only() {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        let old = client.prefs.bindings().next().unwrap();
        let free = ('a'..='z')
            .find(|&ch| {
                !client.prefs.bindings().any(|key| key == ch) && client.prefs.clone().bind(0, ch)
            })
            .unwrap();
        assert!(client.prefs.bind(0, free));
        let code = Keycode::from_i32(free as i32).unwrap();
        assert_eq!(client.keyboard(code, Mod::empty(), &session), key(old));
        assert_eq!(
            client.keyboard(Keycode::UP, Mod::empty(), &session),
            key('w')
        );
        session.mode = Mode::Carried;
        assert_eq!(client.keyboard(code, Mod::empty(), &session), key(free));
    }

    /// Save into a folder that does not exist, then open and leave the slot
    /// screen. Only the save itself gets the error sound, although its
    /// warning stays until the next key.
    #[test]
    fn a_failed_save_does_not_spoil_later_sounds() {
        let mut client = client();
        client.slots = Slots::new(Path::new("/no/such/folder/manual"));
        let mut session = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&session);
        table.with_storage(|_, _, storage| {
            let mut sound = |cmd| accepted(&client.send(cmd, &mut session, storage));
            assert!(!sound(client::Command::Save {}));
            assert!(!sound(client::Command::Save {}));
            assert!(sound(client::Command::Slot { index: Some(1) }));
            assert!(sound(client::Command::Back {}));
        });
        assert_eq!(session.notice, Some(Notice::SaveFailed));
    }

    /// Esc on the map opens the main menu of the window and closes it again.
    /// The arrows move its cursor around, its keys and Enter open the pages of
    /// the window, and only the last row saves and ends the game.
    #[test]
    fn esc_opens_the_main_menu_of_the_window() {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&session);
        let before = encode(&session);
        client.slots = Slots::new(&table.slots.paths[0]);
        // False when the game has ended.
        let mut press = |client: &mut Client, session: &mut Session<'static>, key| {
            let request = client.key_down(key, Mod::empty(), false, session);
            table.with_storage(|_, _, storage| {
                let mut shown = Snapshot::new(session, client.status(None), client.language);
                let _ = client.sound_cursor.take(&shown.heard);
                request.map_or(true, |r| client.handle(r, session, storage, &mut shown))
            })
        };
        for (keys, menu, settings, tongue, slot) in [
            (vec![], Some(0), false, false, None),
            (vec![Keycode::W], Some(0), false, false, None),
            (vec![Keycode::ESCAPE], None, false, false, None),
            (vec![Keycode::UP], Some(4), false, false, None),
            (
                vec![Keycode::UP, Keycode::DOWN],
                Some(0),
                false,
                false,
                None,
            ),
            (vec![Keycode::RETURN], None, true, false, None),
            (vec![Keycode::F2], None, false, true, None),
            (vec![Keycode::F3], None, false, false, Some(0)),
        ] {
            client.settings = false;
            client.tongue = None;
            client.slots.selected = None;
            for key in std::iter::once(Keycode::ESCAPE).chain(keys.clone()) {
                assert!(press(&mut client, &mut session, key), "{keys:?}");
            }
            assert_eq!(client.menu, menu, "{keys:?}");
            assert_eq!(client.settings, settings, "{keys:?}");
            assert_eq!(client.tongue.is_some(), tongue, "{keys:?}");
            assert_eq!(client.slots.selected, slot, "{keys:?}");
            client.menu = None;
        }
        client.slots.selected = None;
        assert!(encode(&session) == before && !client.slots.paths[0].exists());
        press(&mut client, &mut session, Keycode::ESCAPE);
        press(&mut client, &mut session, Keycode::UP);
        assert!(!press(&mut client, &mut session, Keycode::RETURN));
        assert!(client.slots.paths[0].exists());
    }

    /// Press real SDL keys. R asks, a repeated or held key and a lone Shift
    /// do nothing, and F2, Ctrl+Y or an arrow cancel without their own effect.
    /// The arrow that cancelled must be pressed again before it walks. Y
    /// restarts and moves the camera back to the survivor.
    #[test]
    fn sdl_keys_answer_the_restart_question() {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&session);
        let fresh = encode(&session);
        table.type_keys("a5", &mut session);
        let played = encode(&session);
        let no = || game(client::Command::Answer { yes: false });
        let mut press = |client: &mut Client, session: &mut Session<'static>, k, held, repeat| {
            let request = client.key_down(k, held, repeat, session);
            if let Some(Request::Game(cmd)) = request.clone() {
                table.with_storage(|_, _, storage| {
                    let reply = client.send(cmd, session, storage);
                    assert!(matches!(reply, Reply::Done), "{reply:?}");
                });
            }
            request
        };
        let none = Mod::empty();
        for (k, held) in [
            (Keycode::R, none),
            (Keycode::N, none),
            (Keycode::Q, none),
            (Keycode::F2, none),
            (Keycode::HOME, none),
            (Keycode::ESCAPE, none),
            (Keycode::RETURN, none),
            (Keycode::Y, Mod::LCTRLMOD),
            (Keycode::LEFT, none),
        ] {
            let asked = press(&mut client, &mut session, Keycode::R, none, false);
            assert_eq!(asked, game(client::Command::Restart {}));
            for (k, held, repeat) in [
                (Keycode::R, none, true),
                (Keycode::LEFT, none, true),
                (Keycode::LSHIFT, Mod::LSHIFTMOD, false),
            ] {
                assert_eq!(press(&mut client, &mut session, k, held, repeat), None);
            }
            assert!(session.question.is_some());
            assert_eq!(press(&mut client, &mut session, k, held, false), no());
            assert_eq!(press(&mut client, &mut session, k, held, true), None);
            assert!(session.question.is_none() && encode(&session) == played);
        }
        assert_eq!(client.language, Language::Ko);
        let left = client.key_down(Keycode::LEFT, none, false, &session);
        assert_eq!(left, key('a'));
        let left = client.key_down(Keycode::LEFT, none, true, &session);
        assert_eq!(left, key('a'));

        client.camera.pan = (90, 40);
        let _ = press(&mut client, &mut session, Keycode::R, none, false);
        assert_eq!(client.camera.pan, (90, 40));
        let _ = press(&mut client, &mut session, Keycode::Y, Mod::LSHIFTMOD, false);
        assert_eq!(client.camera.pan, (0, 0));
        assert!(encode(&session) == fresh);
    }

    /// Draw the window and click in it. The sidebar has a restart button on
    /// its last page. It opens the question, whose two answers are then the
    /// only buttons. A click beside them, on the map or with another mouse
    /// button cancels, and the wheel does nothing. The one test that may
    /// start SDL calls this, see `graphics/terrain.rs`.
    pub(in crate::graphics) fn restart_with_the_mouse(display: &mut Display) {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&session);
        let fresh = encode(&session);
        table.type_keys("a5", &mut session);
        let played = encode(&session);
        let mut shown = Snapshot::new(&session, client.status(None), client.language);
        client.page = shown.actions.len().div_ceil(10) - 1;
        let answer = |yes| Command::Send(client::Command::Answer { yes });
        let restart = Command::Send(client::Command::Restart {});
        let find = |display: &Display, wanted: &Command| {
            let mut buttons = display.buttons.iter();
            buttons.find(|(_, cmd)| cmd == wanted).unwrap().0.center()
        };
        let click = |at: sdl2::rect::Point, mouse_btn| Event::MouseButtonDown {
            timestamp: 0,
            window_id: 0,
            which: 0,
            mouse_btn,
            clicks: 1,
            x: at.x(),
            y: at.y(),
        };
        let corner = sdl2::rect::Point::new(2, 2);
        let middle = map_rect().center();
        for language in [Language::Ko, Language::En] {
            client.language = language;
            for (at, mouse_btn) in [
                (Some(answer(false)), MouseButton::Left),
                (None, MouseButton::Left),
                (None, MouseButton::Right),
                (None, MouseButton::Middle),
                (Some(answer(true)), MouseButton::Right),
                (Some(answer(true)), MouseButton::Left),
            ] {
                let yes = at == Some(answer(true)) && mouse_btn == MouseButton::Left;
                shown = Snapshot::new(&session, client.status(None), language);
                paint(&session, &client, display, &shown).unwrap();
                let ask = click(find(display, &restart), MouseButton::Left);
                for event in [
                    ask,
                    Event::MouseWheel {
                        timestamp: 0,
                        window_id: 0,
                        which: 0,
                        x: 0,
                        y: 1,
                        direction: sdl2::mouse::MouseWheelDirection::Normal,
                        precise_x: 0.,
                        precise_y: 1.,
                        mouse_x: middle.x(),
                        mouse_y: middle.y(),
                    },
                ] {
                    if let Some(request) = client.event(event, &session, &shown, display) {
                        table.with_storage(|_, _, storage| {
                            assert!(client.handle(request, &mut session, storage, &mut shown));
                        });
                    }
                    assert!(shown.question.is_some() && encode(&session) == played);
                    paint(&session, &client, display, &shown).unwrap();
                }
                let buttons: Vec<_> = display.buttons.iter().map(|(_, cmd)| cmd.clone()).collect();
                assert_eq!(buttons, [answer(true), answer(false)]);
                let at = at.map_or(corner, |cmd| find(display, &cmd));
                let request = client.event(click(at, mouse_btn), &session, &shown, display);
                table.with_storage(|_, _, storage| {
                    let request = request.expect("every click is an answer");
                    assert!(client.handle(request, &mut session, storage, &mut shown));
                });
                assert!(shown.question.is_none());
                assert!(encode(&session) == if yes { fresh.clone() } else { played.clone() });
            }
            table.type_keys("a5", &mut session);
        }
    }

    /// Draw a route and the slot screen in both projections. The snapshot
    /// alone decides what is shown: taking the route and the slots away from
    /// the window behind its back changes no pixel, and giving the snapshot
    /// another status does. The one test that may start SDL calls this, see
    /// `graphics/terrain.rs`.
    pub(in crate::graphics) fn the_desk_comes_from_the_snapshot(display: &mut Display) {
        use sdl2::pixels::PixelFormatEnum;
        let root = asset_root(Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut session = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&session);
        let from = session.mission.world.player();
        let target = (from.x - 3..=from.x + 3)
            .flat_map(|x| [from.y - 3, from.y + 3].map(|y| Point { x, y }))
            .find(|&at| Walk::plan(&session, at).is_some())
            .expect("known floor");
        let commands = |display: &Display| -> Vec<_> {
            let buttons = display.buttons.iter();
            buttons.map(|(_, cmd)| cmd.clone()).collect()
        };
        for (tiles, language) in [(0, Language::Ko), (3, Language::En)] {
            display.set_tiles(&root, tiles).unwrap();
            let mut client = client();
            client.language = language;
            client.slots = Slots::new(&table.slots.paths[0]);
            let mut shown = Snapshot::new(&session, client.status(None), language);
            let mut picture = |client: &Client, shown: &Snapshot| {
                paint(&session, client, display, shown).unwrap();
                let format = PixelFormatEnum::RGB24;
                let pixels = display.canvas.read_pixels(None, format).unwrap();
                (pixels, commands(display))
            };
            let plain = picture(&client, &shown);
            client.walk = Walk::plan(&session, target);
            assert!(
                plain == picture(&client, &shown),
                "the snapshot has no route"
            );
            shown.status = client.status(None);
            let route = picture(&client, &shown);
            assert!(plain.0 != route.0 && route.1.ends_with(&[Command::Walk, Command::Stop]));
            client.walk.as_mut().unwrap().due = Some(Instant::now());
            shown.status = client.status(None);
            let moving = picture(&client, &shown);
            assert!(!moving.1.contains(&Command::Walk) && moving.1.ends_with(&[Command::Stop]));
            client.walk = None;
            assert!(moving == picture(&client, &shown));
            shown.status = client.status(None);
            assert!(plain == picture(&client, &shown));

            client.slots.select(Some(1));
            assert!(
                plain == picture(&client, &shown),
                "the slots are not shown yet"
            );
            shown.status = client.status(None);
            let slots = picture(&client, &shown);
            assert!(slots.1.contains(&Command::Load) && !slots.1.contains(&Command::Center));
            client.slots.pending = Some(crate::client::slots::Action::Write);
            assert!(slots == picture(&client, &shown));
            shown.status = client.status(None);
            let asked = picture(&client, &shown);
            assert!(slots.0 != asked.0 && slots.1 == asked.1);
        }
        display.set_tiles(&root, 0).unwrap();

        // What only the window changes has to reach the snapshot as well.
        let mut client = client();
        let mut shown = Snapshot::new(&session, client.status(None), client.language);
        for cmd in [Command::Settings, Command::Language, Command::ToggleCamera] {
            client.walk = Walk::plan(&session, target);
            shown.status = client.status(None);
            table.with_storage(|_, _, storage| {
                let zoom = Request::Window(Command::Zoom(1));
                assert!(client.handle(zoom, &mut session, storage, &mut shown));
                assert!(shown.status.route.is_some());
                assert!(client.handle(Request::Window(cmd), &mut session, storage, &mut shown));
            });
            assert!(client.walk.is_none() && shown.status.route.is_none());
        }
    }

    /// Send an accepted, a refused and a meaningless key through the window.
    /// The refusal is shown in both languages and the game keeps its bytes.
    #[test]
    fn a_refusal_is_shown_and_changes_nothing() {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        let mut table = Table::new(&session);
        let before = encode(&session);
        let refused = client::Command::Key { key: 'r' };
        let enter = client::Command::Press { key: Input::Enter };
        table.with_storage(|_, _, storage| {
            for (language, text) in [
                (Language::Ko, "지금은 이 조작을 할 수 없습니다."),
                (Language::En, "Cannot do that right now."),
            ] {
                client.language = language;
                let reply = client.send(refused.clone(), &mut session, storage);
                assert!(matches!(reply, Reply::Refused(_)));
                assert_eq!(client.error.as_deref(), Some(text));
                assert!(!client
                    .error
                    .as_deref()
                    .unwrap()
                    .contains("restart has its own command"));
            }
            assert!(matches!(
                client.send(enter, &mut session, storage),
                Reply::Ignored
            ));
        });
        assert!(encode(&session) == before);
        table.with_storage(|_, _, storage| {
            let step = client::Command::Key { key: 'a' };
            assert!(matches!(
                client.send(step, &mut session, storage),
                Reply::Done
            ));
        });
        assert_eq!(client.error, None);
        assert_eq!(session.commands(), "a");
    }

    /// What: the window says why a transfer moved nothing, in its language.
    /// Why: it drew a general refusal over the reason. How: choose to move a
    /// built-in gun, which stays, by key and by typed text in both languages.
    #[test]
    fn a_transfer_that_moves_nothing_says_why() {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        let world = &mut session.mission.world;
        let here = world.player();
        let at = (here.x - 1..=here.x + 1)
            .flat_map(|x| (here.y - 1..=here.y + 1).map(move |y| Point { x, y }))
            .find(|&at| world.place_item_by_id(at, "bio_laser_gun", 1).is_ok())
            .unwrap();
        let items = world.place_items(TransferPlace::Ground(at));
        let gun = item_row(items.into_iter().max().unwrap()).unwrap();
        let mut table = Table::new(&session);
        session.open_panel("transfer").unwrap();
        // The cursor is saved with the game, so it goes to the row first.
        session.pick("transfer", gun, ' ').unwrap();
        let before = encode(&session);
        let choose = |action| client::Command::Choose {
            panel: "transfer".into(),
            row: gun,
            action,
        };
        let key = |key| client::Command::Key { key };
        table.with_storage(|_, _, storage| {
            for (language, text) in [
                (
                    Language::Ko,
                    "1개를 옮기지 못했습니다. 옮길 수 없는 물품입니다.",
                ),
                (Language::En, "Nothing moved, left 1. Cannot be moved."),
            ] {
                client.language = language;
                let reply = client.send(choose('b'), &mut session, storage);
                assert!(matches!(reply, Reply::Refused(_)));
                assert_eq!(client.error.as_deref(), Some(text));

                let _ = client.send(choose('c'), &mut session, storage);
                let _ = client.send(key('b'), &mut session, storage);
                let reply = client.send(key('\n'), &mut session, storage);
                assert!(matches!(reply, Reply::Refused(_)));
                assert_eq!(client.error.as_deref(), Some(text));
                let _ = client.send(key('\u{1b}'), &mut session, storage);
            }
        });
        assert!(encode(&session) == before);
    }

    fn index(id: &str) -> usize {
        Locale::named(id).unwrap().index()
    }

    /// F2 opens the list, the arrows move in it and not the survivor, Enter
    /// chooses and F2 or Esc close it. The game does not change.
    #[test]
    fn the_language_page_takes_the_keys_and_spends_no_time() {
        let mut client = client();
        let session = campaign(CampaignRules::default(), None);
        let before = encode(&session);
        let press = |client: &mut Client, key| {
            let request = client.keyboard(key, Mod::empty(), &session);
            if let Some(Request::Window(cmd)) = &request {
                client.adjust(cmd.clone(), &session);
            }
            assert!(!matches!(request, Some(Request::Game(_))), "{request:?}");
        };
        press(&mut client, Keycode::F2);
        assert_eq!(client.tongue, Some(index("ko_KR")));
        press(&mut client, Keycode::DOWN);
        assert_eq!(client.tongue, Some(index("pl_PL")));
        press(&mut client, Keycode::LEFT);
        assert_eq!(client.tongue, Some(index("de_DE")));
        press(&mut client, Keycode::A);
        press(&mut client, Keycode::RETURN);
        assert_eq!(client.tongue, None);
        assert_eq!(client.language.locale().id, "de_DE");
        assert_eq!(client.prefs.language.as_deref(), Some("de_DE"));
        press(&mut client, Keycode::F2);
        press(&mut client, Keycode::ESCAPE);
        assert_eq!(client.tongue, None);
        assert_eq!(client.language.locale().id, "de_DE");
        client.adjust(Command::Defaults, &session);
        assert_eq!(client.prefs.language.as_deref(), Some("de_DE"));
        assert_eq!(encode(&session), before);
    }

    /// The choice is in the settings file and starts the next client, with
    /// the bindings and the zoom as they were. --lang is for one start only.
    #[test]
    fn the_chosen_language_survives_a_restart() {
        let file = std::env::temp_dir().join(format!("crt-lang-{}.json", std::process::id()));
        let session = campaign(CampaignRules::default(), None);
        for title in [false, true] {
            let _ = std::fs::remove_file(&file);
            let mut first = client();
            first.path = Some(file.clone());
            assert!(first.prefs.bind(0, 'i'));
            first.prefs.zoom = 2;
            if title {
                first.speak(index("fr_FR"));
                first.persist();
            } else {
                first.adjust(Command::Speak(index("fr_FR")), &session);
            }
            assert_eq!(first.error, None);
            let read = Settings::read(Some(&file));
            assert_eq!(read.language.as_deref(), Some("fr_FR"));
            assert_eq!((read.zoom, read.keys[0]), (2, 'i'));
            assert_eq!(initial(None, &read).id, "fr_FR");
            assert_eq!(initial(Locale::named("de"), &read).id, "de_DE");
            first.adjust(Command::Zoom(1), &session);
            let read = Settings::read(Some(&file));
            assert_eq!(read.language.as_deref(), Some("fr_FR"));
        }
        std::fs::remove_file(&file).unwrap();
        assert_eq!(initial(None, &Settings::default()).id, "ko_KR");
        let mut lost = client();
        lost.speak(index("ja_JP"));
        lost.persist();
        assert_eq!(lost.language.locale().id, "ja_JP");
        assert!(lost.error.is_some());
    }

    /// The window draws the main menu and the language page over the game with
    /// a button for each entry and one to close them, and draws the side panel with a very
    /// long translated name. SDL allows one thread, so another test calls it.
    pub(in crate::graphics) fn the_language_page_is_drawn(display: &mut Display) {
        let mut client = client();
        let mut session = campaign(CampaignRules::default(), None);
        let shown = Snapshot::new(&session, client.status(None), client.language);
        client.menu = Some(0);
        paint(&session, &client, display, &shown).unwrap();
        let commands: Vec<_> = display.buttons.iter().map(|(_, c)| c.clone()).collect();
        let mut expected = main_menu(client.language).map(|e| e.pick).to_vec();
        expected.push(Command::Back);
        assert_eq!(commands, expected);
        client.menu = None;
        client.tongue = Some(0);
        paint(&session, &client, display, &shown).unwrap();
        let commands: Vec<_> = display.buttons.iter().map(|(_, c)| c.clone()).collect();
        let mut expected: Vec<_> = (0..13).map(Command::Speak).collect();
        expected.push(Command::Back);
        assert_eq!(commands, expected);
        let speak = display.buttons[0].0.center();
        assert!(client
            .square((speak.x(), speak.y()), &shown, display)
            .is_none());
        client.tongue = None;

        let player = session.mission.world.player();
        let data = &crate::client::tests::checkout().0;
        let kind = data.item_kind("bat_metal_bolted").unwrap();
        let world = &mut session.mission.world;
        let at = (1..=3)
            .flat_map(|step| {
                [(step, 0), (0, step), (-step, 0), (0, -step)].map(|(x, y)| Point {
                    x: player.x.wrapping_add_signed(x),
                    y: player.y.wrapping_add_signed(y),
                })
            })
            .find(|&at| {
                let free = world.can_see(at) && world.items_at(at).is_empty();
                free && world.place_item(at, kind, 1).is_ok()
            })
            .expect("a free square");
        let po = format!(
            "msgid \"\"\nmsgstr \"\"\n\"Content-Type: text/plain; charset=UTF-8\\n\"\n\
             \"Content-Transfer-Encoding: 8bit\\n\"\n\
             \"Plural-Forms: nplurals=1; plural=0;\\n\"\n\n\
             msgid \"bolted bat\"\nmsgstr \"{}\"\n",
            "漢".repeat(100_000)
        );
        client.language = crate::translate::Tongue::from_po("fr_FR", &po);
        let shown = Snapshot::new(&session, client.status(None), client.language);
        // The mouse on the square puts its text into the side panel.
        paint(&session, &client, display, &shown).unwrap();
        let spot = display.view.expect("a map").square(at).center();
        client.cursor = (spot.x(), spot.y());
        assert_eq!(display.map_tile(client.cursor), Some(at));
        let view = View {
            language: client.language,
            color: false,
        };
        let mission = &session.mission;
        assert!(view.inspect(mission, at).contains('漢'));
        paint(&session, &client, display, &shown).unwrap();
    }
}
