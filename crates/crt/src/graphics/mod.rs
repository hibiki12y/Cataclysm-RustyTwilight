//! Optional SDL frontend. Session remains the single owner of the game,
//! including replay recording, action costs and checkpoint boundaries.

mod atlas;
mod audio;
mod draw;
mod settings;
mod slots;
mod terrain;
mod travel;
use travel::Walk;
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
use slots::{Action, Slots, Storage};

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
    checkpoint::{Autosave, Slot},
    controls::{Mode, Notice, Session},
    view::{graphical::Panel, Language},
};
use audio::Audio;
use draw::{Display, HEIGHT, WIDTH};
use settings::{key_char, Settings, TILESETS, ZOOMS};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Key(char),
    Open(char),
    Inspect(char, u64),
    Preview(Point),
    Walk,
    Stop,
    Stride,
    Back,
    Save,
    Load,
    Slots,
    Select(usize),
    Cycle(i32),
    Actions,
    Scroll(i32),
    Settings,
    Language,
    Tiles,
    Zoom(i32),
    Center,
    Music,
    Sounds,
    Volume(i32),
    Motion,
    Rebind(usize),
    Defaults,
    Quit,
}

#[derive(Default)]
struct Camera {
    pan: (i32, i32),
    drag: Option<(i32, i32)>,
    motion: Option<(Instant, i32, i32)>,
}

impl Camera {
    fn track(&mut self, from: Point, to: Point, animate: bool) {
        if from == to {
            return;
        }
        self.pan = (0, 0);
        let dx = i32::from(to.x) - i32::from(from.x);
        let dy = i32::from(to.y) - i32::from(from.y);
        self.motion = (animate && dx.abs().max(dy.abs()) <= 2).then(|| (Instant::now(), dx, dy));
    }

    fn pixels(&self, zoom: i32) -> (i32, i32) {
        let Some((when, dx, dy)) = self.motion else {
            return (0, 0);
        };
        let progress = (when.elapsed().as_secs_f32() / 0.135).min(1.);
        let left = (1. - progress).powi(2) * zoom as f32;
        (
            (dx as f32 * left).round() as i32,
            (dy as f32 * left).round() as i32,
        )
    }
}

struct Client {
    prefs: Settings,
    path: Option<PathBuf>,
    language: Language,
    camera: Camera,
    cursor: (i32, i32),
    settings: bool,
    slots: Slots,
    page: usize,
    walk: Option<Walk>,
    binding: Option<usize>,
    audio: Option<Audio>,
    error: Option<String>,
}

impl Client {
    fn new(sdl: &sdl2::Sdl, root: &Path, language: Language, manual: &Path) -> Self {
        let path = Settings::path();
        let prefs = Settings::read(path.as_deref());
        let audio = Audio::open(sdl, root)
            .map_err(|e| eprintln!("SDL audio unavailable: {e}"))
            .ok();
        if let Some(audio) = &audio {
            audio.update(&prefs);
        }
        Self {
            prefs,
            path,
            language,
            camera: Camera::default(),
            cursor: (-1, -1),
            settings: false,
            slots: Slots::new(manual),
            page: 0,
            walk: None,
            binding: None,
            audio,
            error: None,
        }
    }

    fn persist(&mut self) {
        if let Some(audio) = &self.audio {
            audio.update(&self.prefs);
        }
        if let Err(err) = self.prefs.save(self.path.as_deref()) {
            self.error = Some(err.to_string());
        }
    }

    fn keyboard(&mut self, key: Keycode, modifiers: Mod, session: &Session) -> Option<Command> {
        use Command::*;
        if key == Keycode::C && modifiers.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD) {
            return Some(Quit);
        }
        if key == Keycode::ESCAPE {
            return Some(Back);
        }
        if self.walk.is_some()
            && matches!(key, Keycode::RETURN | Keycode::KP_ENTER | Keycode::SPACE)
        {
            return Some(Walk);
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
                Keycode::F2 => Some(Language),
                Keycode::F3 => Some(Back),
                Keycode::UP => Some(Cycle(-1)),
                Keycode::DOWN => Some(Cycle(1)),
                Keycode::P => Some(Save),
                Keycode::L => Some(Load),
                Keycode::RETURN | Keycode::KP_ENTER => {
                    self.slots.pending.map(|action| match action {
                        Action::Write => Save,
                        Action::Read => Load,
                    })
                }
                _ => key_char(key, modifiers).and_then(|ch| match ch {
                    '1'..='4' => Some(Select(ch as usize - '1' as usize)),
                    _ => None,
                }),
            };
        }
        match key {
            Keycode::F4 if !self.settings => return Some(Actions),
            Keycode::F3 if !self.settings => return Some(Slots),
            Keycode::F1 => return Some(Settings),
            Keycode::F2 => return Some(Language),
            Keycode::HOME => return Some(Center),
            Keycode::PAGEUP => return Some(Zoom(1)),
            Keycode::PAGEDOWN => return Some(Zoom(-1)),
            _ => {}
        }
        if self.settings {
            return None;
        }
        let ch = key_char(key, modifiers)?;
        if session.editing() {
            if matches!(
                key,
                Keycode::UP | Keycode::DOWN | Keycode::LEFT | Keycode::RIGHT
            ) {
                return None;
            }
            return Some(Key(ch));
        }
        let ch = match (session.mode, key) {
            (Mode::Homestead, Keycode::UP) => '8',
            (Mode::Homestead, Keycode::DOWN) => '2',
            (Mode::Homestead, Keycode::LEFT) => '4',
            (Mode::Homestead, Keycode::RIGHT) => '6',
            (Mode::Mobility, Keycode::UP) => '8',
            (Mode::Mobility, Keycode::DOWN) => '2',
            (Mode::Mobility, Keycode::LEFT) => '4',
            (Mode::Mobility, Keycode::RIGHT) => '6',
            (Mode::Tactics | Mode::Powers | Mode::Community, Keycode::UP) => 'k',
            (Mode::Tactics | Mode::Powers | Mode::Community, Keycode::DOWN) => 'j',
            (Mode::Tactics | Mode::Powers | Mode::Community, Keycode::LEFT) => '[',
            (Mode::Tactics | Mode::Powers | Mode::Community, Keycode::RIGHT) => ']',
            (Mode::Vehicle, Keycode::UP) if draw::scrollable(session) => 'k',
            (Mode::Vehicle, Keycode::DOWN) if draw::scrollable(session) => 'j',
            _ => ch,
        };
        match ch {
            'p' => Some(Save),
            'q' => Some(Quit),
            _ if session.mode == Mode::Move
                && !session.start_menu_visible()
                && key.into_i32() < 128 =>
            {
                Some(Key(self.prefs.mapping(ch)))
            }
            _ => Some(Key(ch)),
        }
    }

    fn command<'a>(
        &mut self,
        cmd: Command,
        game: &mut Session<'a>,
        storage: &mut Storage<'a, '_>,
    ) -> bool {
        let mut valid = true;
        self.error = None;
        let prior = self.prefs.clone();
        let mode = game.mode;
        let vehicle_tab = game.vehicle.input;
        let editing = game.editing();
        if self.walk.is_some() && !matches!(cmd, Command::Walk | Command::Stride | Command::Zoom(_))
        {
            self.walk = None;
            if cmd == Command::Back {
                return true;
            }
        }
        match cmd {
            Command::Quit => return false,
            Command::Stop => {}
            Command::Preview(target) => {
                self.walk = Walk::plan(game, target);
                if self.walk.is_none() {
                    self.error = Some(
                        self.language
                            .text(
                                "아는 지형에 이동 가능한 칸을 선택하세요.",
                                "Choose a reachable tile on known terrain.",
                            )
                            .into(),
                    );
                    valid = false;
                }
            }
            Command::Walk => {
                if let Some(walk) = &mut self.walk {
                    if walk.due.is_some() {
                        self.walk = None;
                    } else {
                        walk.due = Some(Instant::now());
                    }
                }
            }
            Command::Stride => {
                if let Some(mut walk) = self.walk.take() {
                    if let Some(key) = walk.next(game) {
                        self.command(Command::Key(key), game, storage);
                        if self.error.is_none()
                            && game.notice != Some(Notice::SaveFailed)
                            && walk.advance(game)
                        {
                            self.walk = Some(walk);
                        }
                    } else {
                        self.error = Some(
                            self.language
                                .text(
                                    "이동 중지. 앞쪽 상황을 확인하세요.",
                                    "Walk stopped. Check the way ahead.",
                                )
                                .into(),
                        );
                    }
                }
                return true;
            }
            Command::Inspect(key, id) => {
                if let Err(err) = travel::inspect(game, key, id) {
                    self.error = Some(err.to_string());
                    valid = false;
                }
            }
            Command::Back if self.slots.selected.is_some() => self.slots.select(None),
            Command::Slots => self.slots.select(Some(self.slots.active)),
            Command::Select(i) => self.slots.select(Some(i)),
            Command::Cycle(delta) => self.slots.change(delta),
            Command::Back if self.binding.is_some() => self.binding = None,
            Command::Back if self.settings => self.settings = false,
            Command::Back if game.start_menu_visible() => {
                return self.command(Command::Key('0'), game, storage);
            }
            Command::Back if game.mode == Mode::Move => return false,
            Command::Back => game.cancel(),
            Command::Settings => {
                self.settings = !self.settings;
                self.binding = None;
            }
            Command::Language => {
                self.language = match self.language {
                    Language::Ko => Language::En,
                    Language::En => Language::Ko,
                }
            }
            Command::Zoom(delta) => self.prefs.zoom_by(delta),
            Command::Center => self.camera = Camera::default(),
            Command::Tiles => self.prefs.tiles = (self.prefs.tiles + 1) % TILESETS.len(),
            Command::Music => self.prefs.music = !self.prefs.music,
            Command::Sounds => self.prefs.sounds = !self.prefs.sounds,
            Command::Motion => self.prefs.animate = !self.prefs.animate,
            Command::Volume(step) => {
                self.prefs.volume = (i32::from(self.prefs.volume) + step).clamp(0, 100) as u8
            }
            Command::Rebind(index) => self.binding = Some(index),
            Command::Defaults => {
                self.prefs = Settings::default();
                self.binding = None;
            }
            Command::Save | Command::Load => {
                let action = if cmd == Command::Save {
                    Action::Write
                } else {
                    Action::Read
                };
                match self.slots.apply(action, game, storage) {
                    Ok(false) => {}
                    Ok(true) if action == Action::Write => game.notice = Some(Notice::Saved),
                    Ok(true) => self.camera = Camera::default(),
                    Err(err) => {
                        self.error = Some(format!(
                            "{}  {err}",
                            self.language.text("슬롯 오류", "Slot error")
                        ));
                        valid = false;
                    }
                }
            }
            Command::Actions => self.page = self.page.wrapping_add(1),
            Command::Scroll(delta) => {
                // Scrolling a list never confirms an action. Reuse the same
                // free cursor moves as replay, including its physical IDs.
                for _ in 0..delta.unsigned_abs() {
                    if game.key(if delta < 0 { 'k' } else { 'j' }).is_err() {
                        valid = false;
                        break;
                    }
                }
            }
            Command::Key(key) | Command::Open(key) => {
                if matches!(cmd, Command::Open(_)) {
                    game.cancel();
                }
                let from = game.mission.world.player();
                if let Err(error) = game.key(key) {
                    valid = false;
                    self.error = Some(match self.language {
                        Language::Ko => "지금은 이 조작을 할 수 없습니다.".into(),
                        Language::En => error.to_string(),
                    });
                } else if storage.autosave.after_input(game).is_err() {
                    game.notice = Some(Notice::SaveFailed);
                    valid = false;
                }
                self.camera
                    .track(from, game.mission.world.player(), self.prefs.animate);
                if key == 'r' && !game.editing() {
                    self.camera = Camera::default();
                }
            }
        }
        if mode != game.mode
            || vehicle_tab != game.vehicle.input
            || editing != game.editing()
            || matches!(cmd, Command::Load)
        {
            self.page = 0;
        }
        if prior != self.prefs {
            self.persist();
        }
        if let Some(audio) = &self.audio {
            audio.cue(&self.prefs, valid);
        }
        true
    }

    fn mouse(&mut self, point: (i32, i32), game: &Session, display: &Display) -> Option<Command> {
        self.cursor = point;
        if let Some(cmd) = display
            .buttons
            .iter()
            .rev()
            .find_map(|(rect, cmd)| rect.contains_point(point).then_some(*cmd))
        {
            return Some(cmd);
        }
        if self.settings || self.slots.selected.is_some() || !draw::map_mode(game) {
            return None;
        }
        let pos = self.map_tile(game)?;
        let here = game
            .aim
            .map_or_else(|| game.mission.world.player(), |aim| aim.target);
        let dx = i32::from(pos.x) - i32::from(here.x);
        let dy = i32::from(pos.y) - i32::from(here.y);
        if game.mode == Mode::Move && game.mission.world.boarded_vehicle().is_some() {
            return match (dx, dy) {
                (0, 0) => Some(Command::Key('5')),
                (0, -1) => Some(Command::Key('w')),
                (0, 1) => Some(Command::Key('s')),
                (-1, 0) => Some(Command::Key('a')),
                (1, 0) => Some(Command::Key('d')),
                _ => None,
            };
        }
        if game.mode == Mode::Move && !game.mission.phase.finished() {
            if self.walk.as_ref().is_some_and(|walk| walk.target == pos) {
                return Some(Command::Walk);
            }
            if let Some(action) = travel::interaction(&game.mission.world, pos, false) {
                return Some(action);
            }
            if dx.abs().max(dy.abs()) > 1 {
                return Some(Command::Preview(pos));
            }
        }
        if dx == 0 && dy == 0 {
            return Some(Command::Key('.'));
        }
        if dx.abs().max(dy.abs()) <= 1 {
            let index = ((dy + 1) * 3 + dx + 1) as usize;
            return Some(Command::Key(b"789456123"[index] as char));
        }
        let zoom = ZOOMS[self.prefs.zoom] as i32;
        self.camera.pan = (-dx * zoom, -dy * zoom);
        None
    }

    fn event(&mut self, event: Event, session: &Session, display: &Display) -> Option<Command> {
        match event {
            Event::Quit { .. }
            | Event::Window {
                win_event: WindowEvent::Close,
                ..
            } => Some(Command::Quit),
            Event::KeyDown {
                keycode: Some(k),
                keymod,
                repeat,
                ..
            } => {
                if repeat
                    && !matches!(
                        k,
                        Keycode::UP
                            | Keycode::DOWN
                            | Keycode::LEFT
                            | Keycode::RIGHT
                            | Keycode::BACKSPACE
                    )
                {
                    return None;
                }
                self.keyboard(k, keymod, session)
            }
            Event::MouseWheel { y, .. } if self.slots.selected.is_some() => {
                Some(Command::Cycle(-y.signum()))
            }
            Event::MouseWheel { y, .. } if !self.settings && draw::map_mode(session) => {
                Some(Command::Zoom(y))
            }
            Event::MouseWheel { y, .. }
                if !self.settings && !session.editing() && draw::scrollable(session) =>
            {
                Some(Command::Key(if y > 0 { 'k' } else { 'j' }))
            }
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Left,
                x,
                y,
                ..
            } => self.mouse((x, y), session, display),
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Right,
                x,
                y,
                ..
            } => {
                self.cursor = (x, y);
                if self.walk.is_some() {
                    return Some(Command::Stop);
                }
                if self.settings || self.slots.selected.is_some() || session.mode != Mode::Move {
                    return Some(Command::Back);
                }
                if !session.mission.phase.finished()
                    && session.mission.world.boarded_vehicle().is_none()
                {
                    if let Some(action) = self
                        .map_tile(session)
                        .and_then(|pos| travel::interaction(&session.mission.world, pos, true))
                    {
                        return Some(action);
                    }
                }
                Some(Command::Center)
            }
            Event::Window {
                win_event: WindowEvent::FocusLost | WindowEvent::Minimized,
                ..
            } if self.walk.is_some() => Some(Command::Stop),
            Event::MouseButtonDown {
                mouse_btn: MouseButton::Middle,
                x,
                y,
                ..
            } => {
                if !self.settings && self.slots.selected.is_none() && draw::map_mode(session) {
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
        Some(Path::new(".")),
        Some(Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.join("gfx").is_dir() && p.join("data/font/unifont.ttf").is_file())
    .map(Path::to_path_buf)
    .context("cannot find BN gfx/ and data/font/ beside the data directory")
}

pub fn play<'a>(
    session: &mut Session<'a>,
    language: Language,
    slot: &Slot<'a>,
    autosave: &mut Autosave<'a>,
    maps: Option<&'a crt_core::MapLibrary>,
    load: Option<&Path>,
) -> Result<()> {
    let mut storage = Storage {
        manual: slot,
        autosave,
        maps,
        load,
    };
    with_window(slot.data_dir, language, slot.path, |window| {
        window.play(session, &mut storage)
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
    language: Language,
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
    let mut client = Client::new(&sdl, &root, language, manual);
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
        let mut panel = Panel::new(session, client.language);
        loop {
            if display.tileset != client.prefs.tiles {
                match display.set_tiles(root, client.prefs.tiles) {
                    Ok(()) => {}
                    Err(e) => {
                        client.error = Some(e.to_string());
                        client.prefs.tiles = display.tileset;
                        client.persist();
                    }
                }
            }
            display.draw(session, client, &panel)?;
            let walking = client.walk.as_ref().and_then(|walk| walk.due);
            let event = if let Some((started, _, _)) = client.camera.motion {
                if started.elapsed() >= Duration::from_millis(135) {
                    client.camera.motion = None;
                }
                events.wait_event_timeout(12)
            } else if let Some(due) = walking {
                events.wait_event_timeout(
                    due.saturating_duration_since(Instant::now())
                        .as_millis()
                        .clamp(1, 165) as u32,
                )
            } else {
                Some(events.wait_event())
            };
            if let Some(event) = event {
                if let Some(cmd) = client.event(event, session, display) {
                    if !client.command(cmd, session, storage) {
                        break;
                    }
                    // Camera animation, dragging and hovering leave the game unchanged.
                    if matches!(
                        cmd,
                        Command::Scroll(_)
                            | Command::Key(_)
                            | Command::Open(_)
                            | Command::Inspect(_, _)
                            | Command::Back
                            | Command::Load
                            | Command::Save
                            | Command::Language
                    ) {
                        panel = Panel::new(session, client.language);
                    }
                }
            }
            if client
                .walk
                .as_ref()
                .and_then(|walk| walk.due)
                .is_some_and(|due| Instant::now() >= due)
            {
                client.command(Command::Stride, session, storage);
                panel = Panel::new(session, client.language);
            }
        }
        Ok(())
    }
}
