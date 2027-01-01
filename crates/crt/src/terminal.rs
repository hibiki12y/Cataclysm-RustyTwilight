mod chart;
mod new_world;
mod travel;

use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::style::ResetColor;
use crossterm::terminal::{
    self, Clear, ClearType, DisableLineWrap, EnableLineWrap, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use crossterm::{execute, queue};

pub(crate) use new_world::create;

use crate::client::slots::{Slots, Storage};
use crate::client::{self, keys, Command, Desk, Input, Reply};
use crate::controls::{Mode, Session};
use crate::mission::tutorial;
use crate::translate::{Languages, Locale};
use crate::view::{
    actions::{has_twin, ActionItem},
    fit_name, Language, View, MIN_COLS, MIN_ROWS,
};

/// What selecting a row in a local overlay does.
#[derive(Clone, Debug, PartialEq)]
enum Pick {
    Cmd(Command),
    /// A key of the overmap that opens a line or a list here.
    Chart(char),
    /// A map note at this square.
    Note([i32; 3]),
    Actions,
    Language,
    /// Save this game and go to the tutorial, which is another one.
    Tutorial,
}

/// How the player left the terminal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum End {
    Quit,
    Tutorial,
}

/// A row of an overlay.
struct Entry {
    key: String,
    label: String,
    pick: Pick,
}

impl Entry {
    fn action(item: ActionItem, pickup: bool, twin: bool) -> Self {
        // A list without a key of its own opens from here.
        let key = match item.key {
            Some('\u{8}') => '←',
            // W wears and w wields. The pickup list also assigns upper-
            // and lowercase letters to different rows.
            Some(key) if pickup || twin => key,
            Some(key) => key.to_ascii_uppercase(),
            None => ' ',
        };
        Self {
            key: key.into(),
            label: item.label,
            pick: Pick::Cmd(item.pick),
        }
    }
}

/// F1 and the main menu are local overlays. Opening, paging or canceling does
/// not touch the session. Only a confirmed selection sends a command.
struct Actions {
    title: &'static str,
    entries: Vec<Entry>,
    index: usize,
}

impl Actions {
    fn new(language: Language, session: &Session) -> Self {
        let mut entries = language.choices(session);
        if let Some(pick) = travel::preview(session) {
            let label = if session.at_travel_destination() {
                language.text("목적지로 출발 확인", "Confirm travel to destination")
            } else {
                language.text("목적지까지 경로 미리보기", "Preview route to destination")
            };
            entries.insert(
                0,
                ActionItem {
                    key: Some('W'),
                    label: label.into(),
                    pick,
                },
            );
        }
        if !session.editing()
            && !session.conversation_prompt()
            && matches!(
                session.mode,
                Mode::Community | Mode::Powers | Mode::Tactics | Mode::Homestead
            )
            && !entries.iter().any(|item| item.key == Some('.'))
        {
            entries.push(ActionItem {
                key: Some('.'),
                label: language.text("실행", "Confirm").into(),
                pick: Command::Key { key: '.' },
            });
        }
        Self {
            title: language.text("F1   행동 선택", "F1   CHOOSE AN ACTION"),
            entries: entries
                .iter()
                .map(|item| {
                    let twin = item.key.is_some_and(|key| has_twin(key, &entries));
                    Entry::action(item.clone(), session.menu.pickup.is_some(), twin)
                })
                .collect(),
            index: 0,
        }
        .on_chart(language, session)
    }

    fn on_chart(mut self, language: Language, session: &Session) -> Self {
        if travel::preview(session).is_some() {
            self.entries.splice(1..1, chart::entries(session, language));
        }
        self
    }

    /// The menu that BN opens with Esc on the map, with the entries that exist
    /// here.
    fn main(language: Language, session: &Session) -> Self {
        let entry = |key: &str, ko, en, pick| Entry {
            key: key.into(),
            label: language.text(ko, en).into(),
            pick,
        };
        Self {
            title: language.text("Esc   메인 메뉴", "Esc   MAIN MENU"),
            entries: vec![
                entry("F1", "행동 목록", "Action menu", Pick::Actions),
                entry("P", "저장", "Save", Pick::Cmd(Command::Save {})),
                entry(
                    "F2",
                    "언어 전환 (한/영)",
                    "Language (KO/EN)",
                    Pick::Language,
                ),
                if session.course.is_some() {
                    let panel = crate::controls::tutorial::PANEL;
                    let id = panel.id.into();
                    let (ko, en) = panel.label;
                    entry("T", ko, en, Pick::Cmd(Command::Panel { id }))
                } else {
                    entry(
                        "T",
                        "저장하고 튜토리얼로",
                        "Save and go to the tutorial",
                        Pick::Tutorial,
                    )
                },
                entry(
                    " ",
                    "저장하고 종료",
                    "Save and quit",
                    Pick::Cmd(Command::SaveQuit {}),
                ),
            ],
            index: 0,
        }
    }

    /// None when nothing can be done now.
    fn list(language: Language, session: &Session) -> Option<Self> {
        Some(Self::new(language, session)).filter(|menu| !menu.entries.is_empty())
    }

    fn is_main(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry.pick, Pick::Actions))
    }

    fn is_notes(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| matches!(entry.pick, Pick::Note(_)))
    }

    fn page(rows: u16) -> usize {
        usize::from(rows.saturating_sub(6)).max(1)
    }

    fn frame(&self, language: Language, (cols, rows): (u16, u16)) -> String {
        let page = Self::page(rows);
        let start = self.index / page * page;
        let mut lines = vec![
            format!(
                "  {}   {}/{}",
                self.title,
                self.index + 1,
                self.entries.len()
            ),
            String::new(),
        ];
        for (i, item) in self.entries.iter().enumerate().skip(start).take(page) {
            lines.push(format!(
                "  {}   {:<2}   {}",
                if i == self.index { '>' } else { ' ' },
                item.key,
                item.label
            ));
        }
        let (ko, en) = if self.is_notes() {
            chart::LIST_KEYS
        } else {
            (
                "  ↑↓ 선택  ←→ 페이지  Enter 실행  F2 언어  Esc 닫기",
                "  ↑↓ Select  ←→ Page  Enter Choose  F2 Lang  Esc Back",
            )
        };
        lines.extend([
            String::new(),
            language.text(ko, en).into(),
            language
                .text(
                    "  목록을 보는 동안 게임 시간은 멈춥니다.",
                    "  Game time is paused while browsing.",
                )
                .into(),
        ]);
        let fitted = lines.iter().map(|line| fit_name(line, usize::from(cols)));
        fitted.collect::<Vec<_>>().join("\n")
    }
    fn navigate(&mut self, code: KeyCode, rows: u16) {
        let n = self.entries.len();
        self.index = match code {
            KeyCode::Up => (self.index + n - 1) % n,
            KeyCode::Down => (self.index + 1) % n,
            KeyCode::Left | KeyCode::PageUp => self.index.saturating_sub(Self::page(rows)),
            KeyCode::Right | KeyCode::PageDown => (self.index + Self::page(rows)).min(n - 1),
            KeyCode::Home => 0,
            KeyCode::End => n - 1,
            _ => self.index,
        };
    }
}

/// Physical keys only. Their meaning comes from the shared table in client/keys.rs.
fn input(code: KeyCode) -> Option<Input> {
    Some(match code {
        KeyCode::Char(ch) => Input::Char(ch),
        KeyCode::Up => Input::Up,
        KeyCode::Down => Input::Down,
        KeyCode::Left => Input::Left,
        KeyCode::Right => Input::Right,
        KeyCode::Enter => Input::Enter,
        KeyCode::Esc => Input::Esc,
        KeyCode::Backspace => Input::Backspace,
        KeyCode::PageUp => Input::PageUp,
        KeyCode::PageDown => Input::PageDown,
        KeyCode::Home => Input::Home,
        KeyCode::End => Input::End,
        _ => return None,
    })
}

fn too_small((cols, rows): (u16, u16)) -> bool {
    cols < MIN_COLS || rows < MIN_ROWS
}

fn size_hint(language: Language) -> String {
    let text = language.text("터미널 최소 크기", "Minimum size");
    format!("{text} {MIN_COLS}x{MIN_ROWS}   Q")
}

/// What a key asks of the game. None means that it changed the overlay
/// or nothing at all.
fn request(
    key: KeyEvent,
    actions: &mut Option<Actions>,
    session: &Session,
    language: Language,
    size: (u16, u16),
) -> Option<Command> {
    let small = too_small(size);
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        return Some(Command::Quit {});
    }
    if session.question.is_some() && !small {
        let held = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
        let plain = !key.modifiers.intersects(held);
        return Some(keys::answer(input(key.code).filter(|_| plain)));
    }
    if key.code == KeyCode::F(1) && !small {
        if actions.is_none()
            && session.mode == Mode::Tactics
            && session.tactics.page == crate::controls::TacticsPage::Styles
        {
            return Some(Command::Key { key: 'i' });
        }
        let open = actions.as_ref().is_some_and(|menu| !menu.is_main());
        *actions = if open {
            None
        } else {
            Actions::list(language, session)
        };
        return None;
    }
    if let Some(menu) = actions {
        return match key.code {
            KeyCode::Esc => {
                *actions = None;
                None
            }
            KeyCode::Char('q' | 'Q') => Some(Command::Quit {}),
            KeyCode::Enter if !small => match menu.entries[menu.index].pick.clone() {
                Pick::Cmd(cmd) => {
                    *actions = None;
                    Some(cmd)
                }
                Pick::Actions => {
                    *actions = Actions::list(language, session);
                    None
                }
                Pick::Language | Pick::Tutorial | Pick::Chart(_) | Pick::Note(_) => None,
            },
            KeyCode::Char('p' | 'P') if menu.is_main() => {
                *actions = None;
                Some(Command::Save {})
            }
            KeyCode::Char('t' | 'T')
                if menu.is_main()
                    && !small
                    && !key.modifiers.intersects(
                        KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
                    ) =>
            {
                let Some(Pick::Cmd(cmd)) = menu
                    .entries
                    .iter()
                    .find(|entry| {
                        matches!(
                            &entry.pick,
                            Pick::Cmd(Command::Panel { id })
                                if id == crate::controls::tutorial::PANEL.id
                        )
                    })
                    .map(|entry| entry.pick.clone())
                else {
                    return None;
                };
                *actions = None;
                Some(cmd)
            }
            code => {
                menu.navigate(code, size.1);
                None
            }
        };
    }
    if small {
        // The game is hidden. Do not answer a prompt nobody can read.
        return match key.code {
            KeyCode::Char('q' | 'Q') => Some(Command::Quit {}),
            KeyCode::Esc if session.question.is_some() || keys::prompt_exit(session).is_none() => {
                Some(Command::Back {})
            }
            _ => None,
        };
    }
    if session.mode == Mode::Community && matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
        let backwards = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
        return keys::trade_tab(session, backwards);
    }
    if key.modifiers == KeyModifiers::CONTROL
        && key.code == KeyCode::Char('u')
        && session.panel().is_some_and(|menu| {
            menu.id == crate::controls::look::LIST_ITEMS.id && menu.edit.is_some()
        })
    {
        return Some(Command::Key { key: '\u{15}' });
    }
    let code = match key.code {
        KeyCode::Tab | KeyCode::BackTab
            if session.mission.scenario_world()
                && session.panel().is_some_and(|menu| {
                    menu.rule_manager() && menu.pages.is_empty() && menu.edit.is_none()
                }) =>
        {
            let back = key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT);
            KeyCode::Char(if back { '[' } else { ']' })
        }
        KeyCode::Tab | KeyCode::BackTab
            if !session.editing()
                && session.menu.pickup.as_ref().is_some_and(|p| {
                    p.choose_cargo().is_none() && p.overflow.is_none() && p.extended.is_none()
                }) =>
        {
            if key.code == KeyCode::BackTab || key.modifiers.contains(KeyModifiers::SHIFT) {
                KeyCode::PageUp
            } else {
                KeyCode::PageDown
            }
        }
        code => code,
    };
    input(code).map(|key| Command::Press { key })
}

/// The key that answered a question, until it is released. Most terminals
/// send a held key as separate presses, so only the time between them tells.
struct Answered {
    code: KeyCode,
    modifiers: KeyModifiers,
    /// Whether the key repeats already.
    repeats: bool,
}

impl Answered {
    /// Most keyboards start to repeat a held key within this delay. Settings
    /// allow a longer one, so a later press can still be a repeat.
    const FIRST: Duration = Duration::from_millis(700);
    /// Repeats follow each other faster than a finger can.
    const NEXT: Duration = Duration::from_millis(150);

    fn by(key: KeyEvent) -> Self {
        // Letting go of Shift first turns a held Y into y.
        let code = match key.code {
            KeyCode::Char(ch) => KeyCode::Char(ch.to_ascii_lowercase()),
            code => code,
        };
        Self {
            code,
            modifiers: key.modifiers - KeyModifiers::SHIFT,
            repeats: false,
        }
    }

    fn same(&self, key: KeyEvent) -> bool {
        let new = Self::by(key);
        (new.code, new.modifiers) == (self.code, self.modifiers)
    }
}

/// What the terminal remembers between two keys.
#[derive(Default)]
struct Keyboard {
    actions: Option<Actions>,
    walk: Option<client::walk::Walk>,
    /// A line or a question of the open overmap.
    ask: Option<chart::Ask>,
    /// The highlighted travel answer. No is always selected at first.
    travel_yes: bool,
    answered: Option<Answered>,
    /// An event that was read to understand the one before it.
    ahead: Option<Event>,
}

impl Keyboard {
    /// Whether this press comes from the key that answered a question and is
    /// still held. After a long pause only the next event can tell: a held key
    /// repeats at once. `next` waits that long for it.
    fn held(
        &mut self,
        key: KeyEvent,
        waited: Duration,
        next: impl FnOnce(Duration) -> io::Result<Option<Event>>,
    ) -> io::Result<bool> {
        let Some(last) = self.answered.take().filter(|last| last.same(key)) else {
            return Ok(false);
        };
        let limit = if last.repeats {
            Answered::NEXT
        } else {
            Answered::FIRST
        };
        let mut held = waited <= limit || key.kind == KeyEventKind::Repeat;
        let mut released = false;
        if !held && !last.repeats {
            match next(Answered::NEXT)? {
                Some(Event::Key(key)) if last.same(key) => {
                    held = true;
                    released = key.kind == KeyEventKind::Release;
                }
                event => self.ahead = event,
            }
        }
        self.answered = (held && !released).then_some(Answered {
            repeats: true,
            ..last
        });
        Ok(held)
    }

    /// The command of a key that came after `waited`. The key that answered a
    /// question does nothing more while it is held.
    fn command(
        &mut self,
        key: KeyEvent,
        waited: Duration,
        next: impl FnOnce(Duration) -> io::Result<Option<Event>>,
        session: &Session,
        language: Language,
        size: (u16, u16),
    ) -> io::Result<Option<Command>> {
        if key.kind == KeyEventKind::Release {
            self.answered = self.answered.take().filter(|last| !last.same(key));
            return Ok(None);
        }
        if self.held(key, waited, next)? {
            return Ok(None);
        }
        if let Some(question) = self.travel_question(session) {
            return Ok(self.travel_answer(question, key, size));
        }
        if let Some(cmd) = self.chart_key(key, session, language, size) {
            return Ok(cmd);
        }
        if key.code == KeyCode::Char('W') && self.actions.is_none() && !too_small(size) {
            if let Some(cmd) = travel::preview(session) {
                return Ok(travel::plain_press(key).then_some(cmd));
            }
        }
        let cmd = request(key, &mut self.actions, session, language, size);
        // A held c can reach the next sleep question in the same keypress.
        let answered = session.question.is_some() && cmd.is_some()
            || matches!(&cmd, Some(Command::Press { key: Input::Char(ch) }) if session.sleep_shortcut(*ch).is_some());
        self.answered = answered.then(|| Answered::by(key));
        Ok(cmd)
    }
}

struct Screen {
    /// The terminal, in case the watcher has put a socket in place of stdin.
    #[cfg(unix)]
    stdin: std::os::fd::OwnedFd,
}

impl Screen {
    fn open() -> io::Result<Self> {
        #[cfg(unix)]
        let stdin = rustix::io::dup(io::stdin())?;
        terminal::enable_raw_mode()?;
        Ok(Self {
            #[cfg(unix)]
            stdin,
        })
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = rustix::stdio::dup2_stdin(&self.stdin);
        let _ = execute!(
            io::stdout(),
            ResetColor,
            EnableLineWrap,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

/// Set when the terminal is gone or a hang-up asks the game to end.
type HangUp = Arc<AtomicBool>;

/// How often a loss of the terminal is looked for.
const TICK: Duration = Duration::from_millis(100);

/// Let each read of the terminal return after a tenth of a second without a
/// byte. Inside a key sequence that is unfinished or unknown, crossterm reads
/// on until a key is complete. A read that waits for ever does not see the
/// socket that replaces stdin.
#[cfg(unix)]
fn end_each_read() -> io::Result<()> {
    use rustix::termios::{tcgetattr, tcsetattr, OptionalActions, SpecialCodeIndex};

    let mut mode = tcgetattr(io::stdin())?;
    mode.special_codes[SpecialCodeIndex::VMIN] = 0;
    mode.special_codes[SpecialCodeIndex::VTIME] = 1;
    tcsetattr(io::stdin(), OptionalActions::Now, &mode)?;
    Ok(())
}

/// Return after `limit` in a row in which no command ran.
#[cfg(unix)]
fn idle_for(busy: &AtomicBool, limit: Duration) {
    let mut since = Instant::now();
    while since.elapsed() < limit {
        std::thread::sleep(TICK);
        if busy.load(Ordering::Relaxed) {
            since = Instant::now();
        }
    }
}

/// The watcher of the terminal. The pages of a new world and the game after
/// them have the same one.
struct Watch {
    lost: HangUp,
    /// Set while a command runs, which may take any time.
    busy: Arc<AtomicBool>,
}

/// Each opened screen calls this, because closing one resets the terminal.
fn watch_terminal() -> io::Result<&'static Watch> {
    static WATCH: OnceLock<Watch> = OnceLock::new();
    #[cfg(unix)]
    end_each_read()?;
    if let Some(watch) = WATCH.get() {
        return Ok(watch);
    }
    let watch = start_watch()?;
    Ok(WATCH.get_or_init(|| watch))
}

/// A terminal can go away without a hang-up signal, when the game has no
/// controlling terminal. The reader of crossterm then repeats an empty read
/// for ever. If that holds the game, give it an idle socket to read instead,
/// so that it gets back to its loop and saves.
#[cfg(unix)]
fn start_watch() -> io::Result<Watch> {
    use std::os::unix::net::UnixStream;
    use std::thread;

    let lost = HangUp::default();
    let busy = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGHUP, Arc::clone(&lost))?;
    let (idle, open) = UnixStream::pair()?;
    idle.set_nonblocking(true)?;
    let watch = Watch {
        lost: Arc::clone(&lost),
        busy: Arc::clone(&busy),
    };
    thread::spawn(move || {
        // A terminal that was hung up does not answer as one any more.
        while !lost.load(Ordering::Relaxed) && io::stdin().is_terminal() {
            thread::sleep(TICK);
        }
        lost.store(true, Ordering::Relaxed);
        // The game usually sees the loss itself and puts the terminal back.
        thread::sleep(Duration::from_millis(500));
        let _ = rustix::stdio::dup2_stdin(&idle);
        // The last resort, for a game that is stuck outside its commands.
        idle_for(&busy, Duration::from_secs(60));
        drop(open);
        std::process::exit(1);
    });
    Ok(watch)
}

#[cfg(not(unix))]
fn start_watch() -> io::Result<Watch> {
    Ok(Watch {
        lost: HangUp::default(),
        busy: Arc::default(),
    })
}

/// The next event, or none when the terminal is lost. Never wait for long in
/// crossterm, which cannot tell.
fn next_event(lost: &AtomicBool) -> io::Result<Option<Event>> {
    while !lost.load(Ordering::Relaxed) {
        if event::poll(TICK)? {
            return event::read().map(Some);
        }
    }
    Ok(None)
}

/// Play until Q or until the terminal is lost. The caller saves after both,
/// and also after an error.
pub(crate) fn play<'a>(
    session: &mut Session<'a>,
    view: View,
    languages: Languages,
    storage: &mut Storage<'a, '_>,
) -> io::Result<End> {
    let tongues = Tongues::new(languages, view.language);
    match interact(session, view, tongues, storage) {
        // Reading or writing a lost terminal fails. That is no other error.
        Err(_) if !io::stdin().is_terminal() => Ok(End::Quit),
        ended => ended,
    }
}

/// Ask once, at the first start, whether the player wants to learn the game.
pub(crate) fn offers_tutorial(save: &Path, language: Language) -> io::Result<bool> {
    let beside = |name| save.with_file_name(name);
    let asked = beside(".crt-tutorial-offered");
    let known = [
        asked.clone(),
        beside(tutorial::FIRST_SAVE),
        tutorial::save_path(Some(save)),
    ];
    let shown = io::stdin().is_terminal() && io::stdout().is_terminal();
    if !shown || known.iter().any(|path| path.exists()) {
        return Ok(false);
    }
    let question = language.text(
        "이 게임이 처음인가요? 짧은 튜토리얼로 시작할 수 있습니다.\n[T] 튜토리얼   [Enter] 바로 게임 시작",
        "New here? You can start with a short tutorial.\n[T] Tutorial   [Enter] Straight to the game",
    );
    print!("{question}\n> ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    // A folder that cannot be written only means the same question again.
    let _ = std::fs::write(asked, "");
    Ok(matches!(answer.trim(), "t" | "T" | "ㅅ" | "y" | "Y"))
}

/// Whether Enter or T chooses the way to the tutorial.
fn picks_tutorial(key: KeyEvent, actions: &Option<Actions>, size: (u16, u16)) -> bool {
    let menu = actions.as_ref().filter(|_| !too_small(size));
    if key.kind == KeyEventKind::Release {
        return false;
    }
    let held = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
    let plain = !key.modifiers.intersects(held);
    match key.code {
        KeyCode::Enter => {
            menu.is_some_and(|menu| matches!(menu.entries[menu.index].pick, Pick::Tutorial))
        }
        KeyCode::Char('t' | 'T') if plain => menu.is_some_and(|menu| {
            menu.is_main()
                && menu
                    .entries
                    .iter()
                    .any(|entry| matches!(entry.pick, Pick::Tutorial))
        }),
        _ => false,
    }
}

fn toggles_language(
    key: KeyEvent,
    actions: &Option<Actions>,
    session: &Session,
    size: (u16, u16),
) -> bool {
    let small = too_small(size);
    if small || session.question.is_some() || key.kind == KeyEventKind::Release {
        return false;
    }
    key.code == KeyCode::F(2)
        || (key.code == KeyCode::Enter
            && actions
                .as_ref()
                .is_some_and(|menu| matches!(menu.entries[menu.index].pick, Pick::Language)))
}

/// The two languages of F2, Korean and one other, with their files.
struct Tongues {
    languages: Languages,
    other: &'static Locale,
}

impl Tongues {
    fn new(languages: Languages, start: Language) -> Self {
        let other = if start.korean() { Language::En } else { start };
        Self {
            languages,
            other: other.locale(),
        }
    }

    /// Files are read once, at the first change. A broken one was reported
    /// at the start or leaves the texts of the game.
    fn after(&mut self, language: Language) -> Language {
        let locale = if language.korean() {
            self.other
        } else {
            Language::Ko.locale()
        };
        self.languages.open(locale).0
    }
}

fn flip_language(
    view: &mut View,
    tongues: &mut Tongues,
    actions: &mut Option<Actions>,
    session: &mut Session,
) {
    view.language = tongues.after(view.language);
    session.set_export_language(view.language);
    if let Some(menu) = actions {
        let index = menu.index;
        let main = menu.is_main();
        *actions = if main {
            Some(Actions::main(view.language, session))
        } else if menu.is_notes() {
            chart::notes(session, view.language)
        } else {
            Actions::list(view.language, session)
        };
        if let Some(next) = actions {
            next.index = index.min(next.entries.len().saturating_sub(1));
        }
    }
}

fn interact<'a>(
    session: &mut Session<'a>,
    mut view: View,
    mut tongues: Tongues,
    storage: &mut Storage<'a, '_>,
) -> io::Result<End> {
    let _screen = Screen::open()?;
    let Watch { lost, busy } = watch_terminal()?;
    let mut out = io::stdout().lock();
    execute!(out, EnterAlternateScreen, Hide, DisableLineWrap)?;
    let mut keyboard = Keyboard::default();
    let mut slots = Slots::new(storage.manual.path);
    let mut idle = Duration::ZERO;
    let mut end;
    loop {
        end = End::Quit;
        let size @ (cols, rows) = terminal::size()?;
        let frame = if too_small(size) {
            size_hint(view.language)
        } else if let Some(menu) = &keyboard.actions {
            menu.frame(view.language, size)
        } else {
            keyboard.play_frame(&view, session, cols, rows)
        };
        queue!(out, MoveTo(0, 0), Clear(ClearType::All))?;
        out.write_all(frame.replace('\n', "\r\n").as_bytes())?;
        out.flush()?;

        // Presses that arrived during the last command were not waited for.
        let ready = Instant::now();
        // A queued input always wins, even when the next step is due now.
        let wait = keyboard.stride_delay(session, &slots, size, ready);
        let cmd = match (keyboard.ahead.take(), wait) {
            (None, Some(delay)) if !event::poll(delay)? && !lost.load(Ordering::Relaxed) => {
                // A timed step is not a new keypress. Count the whole wait
                // between keys when filtering a held answer.
                idle += ready.elapsed();
                Command::Stride {}
            }
            (event, _) => {
                let event = match event {
                    Some(event) => event,
                    None => match next_event(lost)? {
                        Some(event) => event,
                        None => break,
                    },
                };
                let Event::Key(key) = event else {
                    continue;
                };
                if toggles_language(key, &keyboard.actions, session, size) {
                    flip_language(&mut view, &mut tongues, &mut keyboard.actions, session);
                    continue;
                }
                let waited = std::mem::take(&mut idle) + ready.elapsed();
                let tutorial = picks_tutorial(key, &keyboard.actions, size);
                if tutorial {
                    keyboard.actions = None;
                    end = End::Tutorial;
                }
                let next = |limit| event::poll(limit)?.then(event::read).transpose();
                match keyboard.command(key, waited, next, session, view.language, size)? {
                    _ if tutorial => Command::SaveQuit {},
                    Some(cmd) => cmd,
                    None => continue,
                }
            }
        };
        // The next frame says that a key was refused. Replays report an error.
        let desk = Desk {
            slots: &mut slots,
            walk: &mut keyboard.walk,
            storage: &mut *storage,
        };
        busy.store(true, Ordering::Relaxed);
        let reply = crate::translate::Tongue::with_message_korean(view.language, || {
            client::apply(cmd, session, desk)
        });
        busy.store(false, Ordering::Relaxed);
        match reply {
            Reply::Quit => break,
            Reply::Menu if !too_small(size) => {
                keyboard.actions = Some(Actions::main(view.language, session));
            }
            _ => {}
        }
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    /// What it checks: the last resort of a lost terminal does not end the
    /// game while a command runs, however long it takes. Why: a long wait in a
    /// large world would be lost without a save. How: give the wait a short
    /// limit and see that it ends only after the command is over.
    #[cfg(unix)]
    #[test]
    fn a_running_command_holds_off_the_last_resort() {
        let busy = Arc::new(AtomicBool::new(true));
        let seen = Arc::clone(&busy);
        let wait = std::thread::spawn(move || idle_for(&seen, Duration::from_millis(300)));
        std::thread::sleep(Duration::from_secs(1));
        assert!(!wait.is_finished());
        busy.store(false, Ordering::Relaxed);
        wait.join().unwrap();
    }

    /// The session key that a real terminal key stands for, if any.
    fn session_key(session: &Session, code: KeyCode) -> Option<char> {
        match keys::translate(input(code)?, session)? {
            Command::Key { key } => Some(key),
            other => panic!("{code:?} was {other:?}"),
        }
    }

    /// Scope changes must leave the toggle and any drafts alone. Enter
    /// the real shelter manager and use terminal events on its two tabs.
    #[test]
    fn terminal_safe_mode_tabs_and_defaults() {
        use crate::client::tests::{shelter, Table};
        use crate::controls::gear_testing::check_frames;
        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(
            Command::Panel {
                id: crate::safe_mode::PANEL.id.into(),
            },
            &mut game,
        );
        let key = |game: &Session, code| {
            request(
                KeyEvent::new(code, KeyModifiers::NONE),
                &mut None,
                game,
                Language::En,
                (MIN_COLS, MIN_ROWS),
            )
        };
        check_frames(&game, |lang| {
            vec![
                lang.text("[전역] 캐릭터", "[Global] Character").into(),
                lang.text("~ 키", "Press ~ to add").into(),
            ]
        });
        let before = game.action_number();
        table.done(key(&game, KeyCode::Tab).unwrap(), &mut game);
        assert_eq!(game.action_number(), before);
        table.done(key(&game, KeyCode::Char('~')).unwrap(), &mut game);
        check_frames(&game, |lang| {
            vec![
                lang.text("전역 [캐릭터]", "Global [Character]").into(),
                lang.text("허용 소리", "Whitelist Sound").into(),
            ]
        });
        assert_eq!(game.action_number(), before + 1);
        assert!(game.safe_mode.enabled);
        assert_eq!(game.safe_mode.global_count, 0);
        table.done(key(&game, KeyCode::BackTab).unwrap(), &mut game);
        assert!(game.panel().unwrap().global_rules());
        table.press(Input::Char('a'), &mut game);
        assert!(key(&game, KeyCode::Tab).is_none());
        assert!(key(&game, KeyCode::BackTab).is_none());
        table.press(Input::Char('~'), &mut game);
        assert_eq!(game.text_field().unwrap().text, "~");
    }

    /// Tab and Backtab turn pickup pages. Exercise the actual terminal
    /// events and make sure a filter draft never receives a page command.
    #[test]
    fn terminal_pickup_tabs_only_turn_open_pages() {
        use crate::client::tests::shelter;

        let mut game = shelter();
        let tab = |game: &Session, code| {
            request(
                KeyEvent::new(code, KeyModifiers::NONE),
                &mut None,
                game,
                Language::En,
                (MIN_COLS, MIN_ROWS),
            )
        };
        assert!(tab(&game, KeyCode::Tab).is_none());
        let world = &mut game.mission.world;
        let at = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|dir| world.player().neighbor(dir))
            .find(|&at| world.can_drop_at(at) && world.map().standing_cost(at).is_some())
            .unwrap();
        world.place_single_by_id(at, "rock").unwrap();
        assert!(!world.manual_pickup());
        game.key('g').unwrap();
        assert_eq!(game.mode, Mode::Nearby);
        assert!(game.menu.pickup.is_none());
        game.cancel();
        game.scenario_action("pickup").unwrap();
        assert!(game.menu.pickup.is_some());
        let menu = Actions::new(Language::En, &game);
        for key in ["l", "h", "w", "W"] {
            assert!(menu.entries.iter().any(|entry| entry.key == key));
        }
        assert_eq!(
            tab(&game, KeyCode::Tab),
            Some(Command::Press {
                key: Input::PageDown
            })
        );
        assert_eq!(
            tab(&game, KeyCode::BackTab),
            Some(Command::Press { key: Input::PageUp })
        );
        game.key('/').unwrap();
        assert!(tab(&game, KeyCode::Tab).is_none());
        assert!(tab(&game, KeyCode::BackTab).is_none());
    }

    /// Physical Tab and BackTab must switch the two shelter inventories.
    /// Pass real terminal events through the client, including during a filter.
    #[test]
    fn terminal_tabs_switch_only_the_trade_lists() {
        use crate::client::tests::{shelter, Table};
        use crate::controls::CommunityInput;

        let mut game = shelter();
        let mut table = Table::new(&game);
        let tab = |game: &Session, code, modifiers| {
            request(
                KeyEvent::new(code, modifiers),
                &mut None,
                game,
                Language::En,
                (MIN_COLS, MIN_ROWS),
            )
        };
        table.type_keys("\"b1", &mut game);
        let initial = game.community.draft();
        for (code, modifiers, side) in [
            (KeyCode::Tab, KeyModifiers::NONE, CommunityInput::Sell),
            (KeyCode::BackTab, KeyModifiers::SHIFT, CommunityInput::Buy),
            (KeyCode::Tab, KeyModifiers::SHIFT, CommunityInput::Sell),
        ] {
            table.done(tab(&game, code, modifiers).unwrap(), &mut game);
            assert_eq!(game.community.input, side);
            assert_eq!(game.community.draft(), initial);
        }
        for key in ['e', '/'] {
            table.press(Input::Char(key), &mut game);
            assert!(tab(&game, KeyCode::Tab, KeyModifiers::NONE).is_none());
            assert!(tab(&game, KeyCode::BackTab, KeyModifiers::SHIFT).is_none());
            table.press(Input::Esc, &mut game);
            assert_eq!(game.community.input, CommunityInput::Sell);
        }
        assert!(game.commands().is_empty());
    }

    /// Ctrl+U clears only the V draft. Esc after clearing must restore
    /// the saved priority and leave the original search in effect.
    #[test]
    fn nearby_priority_ctrl_u_edits_only_the_open_line() {
        use crate::client::tests::{shelter, Table};
        let mut game = shelter();
        let world = &mut game.mission.world;
        let ground = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|dir| world.player().neighbor(dir))
            .find(|&at| world.gaze().sees_items(at) && world.can_drop_at(at))
            .unwrap();
        world.place_single_by_id(ground, "rock").unwrap();
        game.scenario_action("listitems").unwrap();
        let mut table = Table::new(&game);
        table.type_keys("frock", &mut game);
        table.press(Input::Enter, &mut game);
        table.type_keys("+rock", &mut game);
        table.press(Input::Enter, &mut game);
        table.press(Input::Char('+'), &mut game);
        let cmd = request(
            KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
            &mut None,
            &game,
            Language::Ko,
            (MIN_COLS, MIN_ROWS),
        )
        .unwrap();
        table.done(cmd, &mut game);
        assert!(game.text_field().unwrap().text.is_empty());
        table.press(Input::Esc, &mut game);
        assert_eq!(game.panel().unwrap().filter, "rock");
        table.press(Input::Char('+'), &mut game);
        assert_eq!(game.text_field().unwrap().text, "rock");
        assert!(game.commands().is_empty());
    }

    /// Play real terminal keys. R only asks, Y restarts, and F1 or Ctrl+Y
    /// cancel although the game knows no such keys. The last entry of the F1
    /// list asks as well. While the window is too small to show the question,
    /// Y does nothing and Esc cancels.
    #[test]
    fn r_and_the_action_list_ask_before_a_restart() {
        use crate::client::tests::{campaign, encode, Table};
        const SIZE: (u16, u16) = (MIN_COLS, MIN_ROWS);
        let mut game = campaign(crate::mission::CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let mut menu = None;
        let fresh = encode(&game);
        table.type_keys("a5", &mut game);
        let played = encode(&game);
        let mut press = |game: &mut Session<'static>, code, held, size| {
            let key = KeyEvent::new(code, held);
            if let Some(cmd) = request(key, &mut menu, game, Language::Ko, size) {
                table.done(cmd, game);
            }
            assert!(game.question.is_none() || menu.is_none());
            game.question.is_some()
        };
        let none = KeyModifiers::NONE;
        for (code, held) in [
            (KeyCode::F(1), none),
            (KeyCode::Tab, none),
            (KeyCode::Char('y'), KeyModifiers::CONTROL),
            (KeyCode::Char('q'), none),
            (KeyCode::Char('r'), none),
            (KeyCode::Enter, none),
        ] {
            assert!(press(&mut game, KeyCode::Char('r'), none, SIZE));
            assert!(!press(&mut game, code, held, SIZE), "{code:?}");
            assert!(encode(&game) == played, "{code:?}");
        }
        assert!(press(&mut game, KeyCode::Char('R'), none, SIZE));
        assert!(press(&mut game, KeyCode::Char('y'), none, (40, 10)));
        assert!(!press(&mut game, KeyCode::Esc, none, (40, 10)));
        assert!(encode(&game) == played);
        for answer in ['n', 'Y'] {
            for code in [KeyCode::F(1), KeyCode::End] {
                assert!(!press(&mut game, code, none, SIZE));
            }
            assert!(press(&mut game, KeyCode::Enter, none, SIZE));
            assert!(encode(&game) == played);
            assert!(!press(&mut game, KeyCode::Char(answer), none, SIZE));
        }
        assert!(encode(&game) == fresh);
    }

    /// Esc closes the main menu again, F1 and its first row open the list of
    /// actions, and P and the other rows send their command. Every frame fits
    /// the smallest screen. None of the keys reaches the game.
    #[test]
    fn the_main_menu_leads_to_actions_saving_and_quitting() {
        const SIZE: (u16, u16) = (MIN_COLS, MIN_ROWS);
        let game = crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
        for language in [Language::Ko, Language::En] {
            for (keys, sent) in [
                (vec![KeyCode::Esc], None),
                (vec![KeyCode::Char('w')], None),
                (vec![KeyCode::Char('p')], Some(Command::Save {})),
                (vec![KeyCode::Char('Q')], Some(Command::Quit {})),
                (vec![KeyCode::Down, KeyCode::Enter], Some(Command::Save {})),
                (
                    vec![KeyCode::Up, KeyCode::Enter],
                    Some(Command::SaveQuit {}),
                ),
                (vec![KeyCode::Enter], None),
                (vec![KeyCode::F(1)], None),
            ] {
                let mut menu = Some(Actions::main(language, &game));
                let frame = menu.as_ref().unwrap().frame(language, (MIN_COLS, MIN_ROWS));
                assert!(frame.lines().count() <= usize::from(MIN_ROWS));
                let wide = |line: &str| line.width() > usize::from(MIN_COLS);
                assert!(!frame.lines().any(wide), "{frame}");
                let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
                let last = keys
                    .iter()
                    .map(|&code| request(press(code), &mut menu, &game, language, SIZE))
                    .last();
                assert_eq!(last, Some(sent.clone()), "{keys:?}");
                let left = menu.map(|menu| menu.is_main());
                let expected = match keys[0] {
                    KeyCode::Char('w' | 'Q') => Some(true),
                    KeyCode::Enter | KeyCode::F(1) => Some(false),
                    _ => None,
                };
                assert_eq!(left, expected, "{keys:?}");
            }
        }
    }

    /// What: pressing T or t on the Esc main menu opens the tutorial. Why: the
    /// menu displays `[T]` next to the tutorial entry, so both Enter and T/t
    /// must work without firing on Ctrl+T or inside submenus. How: invoke
    /// `picks_tutorial` on `Actions::main` and `Actions::list`.
    #[test]
    fn main_menu_t_shortcut_opens_tutorial() {
        const SIZE: (u16, u16) = (MIN_COLS, MIN_ROWS);
        let game = crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
        for language in [Language::Ko, Language::En] {
            let main = Some(Actions::main(language, &game));
            let list = Actions::list(language, &game);
            assert!(picks_tutorial(
                KeyEvent::new(KeyCode::Char('T'), KeyModifiers::SHIFT),
                &main,
                SIZE
            ));
            assert!(picks_tutorial(
                KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE),
                &main,
                SIZE
            ));
            assert!(!picks_tutorial(
                KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL),
                &main,
                SIZE
            ));
            assert!(!picks_tutorial(
                KeyEvent::new(KeyCode::Char('T'), KeyModifiers::SHIFT),
                &list,
                SIZE
            ));
        }
    }

    /// What: pressing T or t on the Esc main menu inside a tutorial lesson
    /// opens Tutorial chapters, while campaigns still go through
    /// `picks_tutorial`. Why: the in-lesson menu prints `T` beside Tutorial
    /// chapters (`Pick::Cmd(Command::Panel)`), so ignoring it left the shortcut
    /// dead (#318). How: open `Actions::main` for the `door` chapter and a
    /// campaign in both KO and EN and test `T`, `t`, `Ctrl+T`, submenus, and
    /// small screens.
    #[test]
    fn main_menu_t_shortcut_opens_tutorial_chapters_in_lesson() {
        const SIZE: (u16, u16) = (MIN_COLS, MIN_ROWS);
        let (data, maps) = crate::client::tests::checkout();
        let chapter = crate::mission::tutorial::Chapter::find("door").unwrap();
        let lesson = chapter.session(data, maps, Default::default()).unwrap();
        let campaign =
            crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
        let expected = Command::Panel {
            id: crate::controls::tutorial::PANEL.id.into(),
        };
        for language in [Language::Ko, Language::En] {
            for (code, mods) in [
                (KeyCode::Char('T'), KeyModifiers::SHIFT),
                (KeyCode::Char('t'), KeyModifiers::NONE),
            ] {
                let mut main = Some(Actions::main(language, &lesson));
                assert!(!picks_tutorial(KeyEvent::new(code, mods), &main, SIZE));
                let cmd = request(
                    KeyEvent::new(code, mods),
                    &mut main,
                    &lesson,
                    language,
                    SIZE,
                );
                assert_eq!(cmd, Some(expected.clone()));
                assert!(main.is_none());

                let mut camp_menu = Some(Actions::main(language, &campaign));
                assert!(picks_tutorial(KeyEvent::new(code, mods), &camp_menu, SIZE));
                assert_eq!(
                    request(
                        KeyEvent::new(code, mods),
                        &mut camp_menu,
                        &campaign,
                        language,
                        SIZE
                    ),
                    None
                );
                assert!(camp_menu.is_some());
            }

            let mut main = Some(Actions::main(language, &lesson));
            assert_eq!(
                request(
                    KeyEvent::new(KeyCode::Char('t'), KeyModifiers::CONTROL),
                    &mut main,
                    &lesson,
                    language,
                    SIZE
                ),
                None
            );
            assert!(main.is_some());
            assert_eq!(
                request(
                    KeyEvent::new(KeyCode::Char('T'), KeyModifiers::SHIFT),
                    &mut main,
                    &lesson,
                    language,
                    (40, 10)
                ),
                None
            );
            assert!(main.is_some());
            let mut list = Actions::list(language, &lesson);
            assert_eq!(
                request(
                    KeyEvent::new(KeyCode::Char('T'), KeyModifiers::SHIFT),
                    &mut list,
                    &lesson,
                    language,
                    SIZE
                ),
                None
            );
        }
    }

    /// Open the question over a pet menu, whose own Esc is held back while the
    /// window is too small to read it. Esc must cancel the hidden question all
    /// the same. The menu stays open, and a second Esc does nothing there.
    #[test]
    fn esc_cancels_a_hidden_question_over_a_submenu() {
        use crate::client::tests::{campaign, Table};
        let mut game = campaign(crate::mission::CampaignRules::default(), None);
        let mut table = Table::new(&game);
        game.mode = Mode::Mobility;
        game.mobility.play = true;
        assert!(keys::prompt_exit(&game).is_some());
        table.done(Command::Restart {}, &mut game);
        let esc = |game: &Session| {
            let key = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
            request(key, &mut None, game, Language::En, (40, 10))
        };
        let cmd = esc(&game).expect("Esc cancels");
        table.done(cmd, &mut game);
        assert_eq!(game.question, None);
        assert_eq!((game.mode, game.mobility.play), (Mode::Mobility, true));
        assert_eq!(esc(&game), None);
    }

    /// Holding c must not answer a second sleep question after the next
    /// half hour. Send consecutive terminal events through the real keyboard.
    #[test]
    fn sleep_shortcuts_do_not_repeat_at_the_next_question() {
        use crate::client::tests::{shelter, Table};
        let mut game = shelter();
        let mut table = Table::new(&game);
        table.done(Command::Action { id: "sleep".into() }, &mut game);
        table.press(Input::Enter, &mut game);
        table.press(Input::Enter, &mut game);
        let mut keyboard = Keyboard::default();
        let mut send = |key, game: &mut Session<'static>| {
            keyboard
                .command(
                    KeyEvent::new(KeyCode::Char(key), KeyModifiers::NONE),
                    Duration::from_millis(40),
                    |_| Ok(None),
                    game,
                    Language::En,
                    (MIN_COLS, MIN_ROWS),
                )
                .unwrap()
        };
        let first = send('c', &mut game).unwrap();
        table.done(first, &mut game);
        assert!(send('c', &mut game).is_none());
        let stop = send('S', &mut game).unwrap();
        table.done(stop, &mut game);
        assert_eq!(
            game.commands(),
            "{sleep:1:.}{sleep-question:2:.}{sleep-question:1:.}"
        );
    }

    /// A terminal sends a held key as many presses: one, a long pause, then
    /// quick repeats. Hold the key that answered a question. The repeats must
    /// not wait, walk, quit or ask again. The same key works again after a
    /// pause or a release, and another key works at once.
    #[test]
    fn a_held_answer_does_nothing_more() {
        use crate::client::{
            tests::{campaign, encode, Table},
            Question,
        };
        const DELAY: Duration = Duration::from_millis(660);
        const REPEAT: Duration = Duration::from_millis(40);
        const TAP: Duration = Duration::from_millis(300);
        let mut game = campaign(crate::mission::CampaignRules::default(), None);
        let mut table = Table::new(&game);
        let mut keyboard = Keyboard::default();
        // True when the key reached the game.
        let mut send = |game: &mut Session<'static>, key, waited| {
            let size = (MIN_COLS, MIN_ROWS);
            let next = |_| Ok(None);
            let cmd = keyboard.command(key, waited, next, game, Language::Ko, size);
            cmd.unwrap().map(|cmd| table.send(cmd, game)).is_some()
        };
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let letter = |ch| press(KeyCode::Char(ch));
        for (answer, held) in [
            (letter('5'), letter('5')),
            // Shift was released first.
            (letter('Y'), letter('y')),
            (letter('r'), letter('r')),
            (press(KeyCode::Up), press(KeyCode::Up)),
            (press(KeyCode::Esc), press(KeyCode::Esc)),
        ] {
            game.question = Some(Question::Restart);
            assert!(send(&mut game, answer, TAP));
            let before = encode(&game);
            for waited in [DELAY, REPEAT, Duration::ZERO, REPEAT] {
                assert!(!send(&mut game, held, waited), "{held:?}");
            }
            assert!(game.question.is_none() && encode(&game) == before);
            assert!(send(&mut game, held, TAP), "{held:?}");

            game.question = Some(Question::Restart);
            assert!(send(&mut game, answer, TAP));
            let kind = KeyEventKind::Release;
            assert!(!send(&mut game, KeyEvent { kind, ..held }, REPEAT));
            assert!(send(&mut game, held, REPEAT), "{held:?}");
        }
        game.question = Some(Question::Restart);
        assert!(send(&mut game, letter('c'), TAP));
        let quit = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert!(send(&mut game, quit, REPEAT));
    }

    /// A keyboard can wait a second or more before it repeats a held key. The
    /// first repeat then looks like a new press, and only the quick one after
    /// it tells. Play whole rows of events, each with the time since the last
    /// one, after N closed the question. Count the N presses that reach the
    /// game: none while the key is held, and each one that was typed.
    #[test]
    fn a_slow_keyboard_does_not_repeat_an_answer() {
        use crate::client::{
            tests::{campaign, encode, Table},
            Question,
        };
        const N: KeyCode = KeyCode::Char('n');
        const UP: KeyCode = KeyCode::Up;
        let on = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
        let off = |code| {
            let (none, kind) = (KeyModifiers::NONE, KeyEventKind::Release);
            Event::Key(KeyEvent::new_with_kind(code, none, kind))
        };
        let resize = || Event::Resize(80, 24);
        for (row, reached) in [
            // Held, with a delay of 0.75, 1 and 2 seconds.
            (vec![(750, on(N)), (40, on(N)), (40, on(N))], vec![]),
            (vec![(1000, on(N)), (110, on(N)), (110, on(N))], vec![]),
            (vec![(2000, on(N)), (33, on(N)), (900, on(N))], vec![N]),
            // A terminal that reports releases. The last N is a new press.
            (vec![(2000, on(N)), (30, off(N)), (90, on(N))], vec![N]),
            // Typed again. What follows must not be lost.
            (vec![(1000, on(N))], vec![N]),
            (vec![(1000, on(N)), (300, on(N))], vec![N, N]),
            (
                vec![(1000, on(N)), (60, on(UP)), (60, on(N))],
                vec![N, UP, N],
            ),
            (vec![(1000, on(N)), (60, resize()), (60, on(N))], vec![N, N]),
            (vec![(1000, on(UP)), (60, on(UP))], vec![UP, UP]),
        ] {
            let mut game = campaign(crate::mission::CampaignRules::default(), None);
            let mut table = Table::new(&game);
            let before = encode(&game);
            game.question = Some(Question::Restart);
            let mut keyboard = Keyboard::default();
            let mut events = std::iter::once((300, on(N))).chain(row.clone()).peekable();
            let mut found = Vec::new();
            loop {
                let (waited, event) = match keyboard.ahead.take() {
                    Some(event) => (0, event),
                    None => match events.next() {
                        Some(row) => row,
                        None => break,
                    },
                };
                let Event::Key(key) = event else { continue };
                let next = |limit: Duration| {
                    let soon = |row: &(u64, Event)| u128::from(row.0) <= limit.as_millis();
                    Ok(events.next_if(soon).map(|row| row.1))
                };
                let (waited, size) = (Duration::from_millis(waited), (MIN_COLS, MIN_ROWS));
                let cmd = keyboard.command(key, waited, next, &game, Language::En, size);
                let Some(cmd) = cmd.unwrap() else { continue };
                if game.question.is_some() {
                    let _ = table.send(cmd, &mut game);
                    assert!(game.question.is_none() && encode(&game) == before);
                } else {
                    found.push(key.code);
                }
            }
            assert_eq!(found, reached, "{row:?}");
        }
    }

    /// Navigate both trap modes via actual terminal key translation.
    /// Only the target changes, even on imported maps with power grids.
    #[test]
    fn arrows_move_the_trap_target_without_switching_tasks() {
        use crate::controls::HomesteadInput;
        use crt_core::Direction;
        let mut s = crate::tests::traps::imported("tr_nailboard", 8);
        s.key('|').unwrap();
        for (task, input) in [('o', HomesteadInput::Deploy), ('y', HomesteadInput::Disarm)] {
            s.key(task).unwrap();
            for (code, dir) in [
                (KeyCode::Down, Direction::South),
                (KeyCode::Left, Direction::West),
                (KeyCode::Up, Direction::North),
                (KeyCode::Right, Direction::East),
            ] {
                s.key(session_key(&s, code).unwrap()).unwrap();
                assert_eq!(s.homestead.input, input);
                assert_eq!(s.homestead.target, dir);
                assert!(s.homestead.valid(&s.mission, s.mode));
            }
        }
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        assert!(s.commands().is_empty());
    }

    /// Only an explicit A may prepare the selected mask. Left still
    /// means west when choosing a drop square for that same item.
    #[test]
    fn carried_left_arrow_does_not_prepare_the_mask() {
        let mut s = crate::tests::traps::imported_hazards(None, 0, 8);
        let world = &mut s.mission.world;
        let kind = world.map().catalog().item_kind("mask_gas").unwrap();
        let id = world.give_starting_item(kind).unwrap();
        s.replay(&format!(";{id}")).unwrap();
        assert_eq!(session_key(&s, KeyCode::Left), None);
        assert!(s.mission.world.can_prepare_gas_mask(id));
        s.key('a').unwrap();
        assert!(s.mission.world.gas_mask(id).unwrap().active);
        assert_eq!(s.commands(), format!(";{id}a"));
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        s.replay(&format!(";{id}d")).unwrap();
        assert_eq!(session_key(&s, KeyCode::Left), Some('a'));
    }

    /// Open a parked food truck. All four arrows are driving keys, which a
    /// survivor outside cannot use: no time passes and the power stays as it
    /// was. In the cooler list the vertical arrows still move the cursor,
    /// and a deliberate K still powers the freezer.
    #[test]
    fn vehicle_arrows_do_not_toggle_the_freezer() {
        let mut s = crate::tests::traps::imported_hazards(None, 0, 8);
        let mut origin = s.mission.world.player();
        origin.x += 4;
        origin.y += 2;
        let id = s
            .mission
            .world
            .spawn_vehicle("food_truck", origin, crt_core::Direction::East, 50)
            .unwrap();
        s.key('$').unwrap();
        let parked = s.mission.world.vehicle(id).unwrap().clone();
        for (code, key) in [
            (KeyCode::Up, 'w'),
            (KeyCode::Left, 'a'),
            (KeyCode::Down, 's'),
            (KeyCode::Right, 'd'),
        ] {
            assert_eq!(session_key(&s, code), Some(key));
            assert!(s.key(key).is_err());
            assert_eq!(s.mode, Mode::Vehicle);
            assert_eq!(s.mission.world.elapsed_moves(), 0);
            assert_eq!(s.mission.world.vehicle(id).unwrap(), &parked);
        }
        s.key('j').unwrap();
        s.key(session_key(&s, KeyCode::Down).unwrap()).unwrap();
        assert_eq!(s.vehicle.index, 1);
        s.key(session_key(&s, KeyCode::Up).unwrap()).unwrap();
        assert_eq!(s.vehicle.index, 0);
        assert_eq!(s.mission.world.elapsed_moves(), 0);
        assert!(s.commands().is_empty());
        s.replay("gk").unwrap();
        assert_eq!(s.commands(), "$k");
        assert_eq!(s.mission.world.elapsed_moves(), 100);
        assert_eq!(s.mission.world.vehicle(id).unwrap().cooling_parts.len(), 1);
    }

    /// Opening and paging the terminal chooser must fit the minimum screen
    /// in Korean and English without adding commands to the live session.
    #[test]
    fn action_chooser_is_free_and_uses_the_current_mode() {
        let data = crate::tests::catalog();
        let mut session = Session::new(
            crate::mission::Start {
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, None)
            .unwrap(),
        );
        session.key(';').unwrap();
        for language in [Language::Ko, Language::En] {
            let mut actions = Actions::new(language, &session);
            assert_eq!(actions.entries[0].key, "E");
            assert_eq!(
                actions.entries[0].pick,
                Pick::Cmd(Command::Key { key: 'e' })
            );
            actions.navigate(KeyCode::Up, MIN_ROWS);
            assert_eq!(actions.index, actions.entries.len() - 1);
            actions.navigate(KeyCode::Down, MIN_ROWS);
            assert_eq!(actions.index, 0);
            for code in [KeyCode::PageDown, KeyCode::Home, KeyCode::End] {
                actions.navigate(code, MIN_ROWS);
                let frame = actions.frame(language, (MIN_COLS, MIN_ROWS));
                assert!(frame.lines().count() <= usize::from(MIN_ROWS));
                assert!(frame
                    .lines()
                    .all(|line| line.width() <= usize::from(MIN_COLS)));
                assert!(frame.contains(language.text("행동 선택", "CHOOSE AN ACTION")));
            }
        }
        assert_eq!(session.mission.world.elapsed_moves(), 0);
        assert!(session.commands().is_empty());
    }

    /// What: `F2` and the `Esc` main menu `F2` row toggle terminal language
    /// live between Korean and English (including from a loaded tongue) and
    /// refresh open overlays while keeping selection index in bounds.
    /// Why: `F2` previously only worked under `--graphics`.
    /// How: test `toggles_language` and `flip_language` across `Actions::main`
    /// and `Actions::list` at `MIN_COLS x MIN_ROWS`.
    #[test]
    fn f2_and_main_menu_toggle_language_live() {
        let mut game =
            crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
        game.set_export_language(Language::Ko);
        let mut view = View {
            language: Language::Ko,
            color: false,
        };
        let mut tongues = Tongues::new(Languages::new(Path::new(""), None), view.language);
        let mut menu = Some(Actions::main(Language::Ko, &game));
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert!(toggles_language(
            press(KeyCode::F(2)),
            &menu,
            &game,
            (MIN_COLS, MIN_ROWS)
        ));
        flip_language(&mut view, &mut tongues, &mut menu, &mut game);
        assert_eq!(view.language, Language::En);
        assert_eq!(game.export_language(), Language::En);
        assert!(menu.as_ref().unwrap().is_main());
        let frame = menu
            .as_ref()
            .unwrap()
            .frame(view.language, (MIN_COLS, MIN_ROWS));
        assert!(frame.contains("Language (KO/EN)"));
        assert!(frame.lines().all(|l| l.width() <= usize::from(MIN_COLS)));
        menu.as_mut().unwrap().index = 2;
        assert!(toggles_language(
            press(KeyCode::Enter),
            &menu,
            &game,
            (MIN_COLS, MIN_ROWS)
        ));
        flip_language(&mut view, &mut tongues, &mut menu, &mut game);
        assert_eq!(view.language, Language::Ko);
        assert_eq!(game.export_language(), Language::Ko);
        assert_eq!(menu.as_ref().unwrap().index, 2);
        assert!(!toggles_language(
            press(KeyCode::F(2)),
            &menu,
            &game,
            (40, 10)
        ));
    }

    /// What: F2 changes between English and the Korean files that were loaded
    /// at the start. Why: the first press stayed Korean and dropped the files
    /// (#166). How: install one entry, press F2 four times and compare.
    #[test]
    fn f2_keeps_the_loaded_files() {
        let root = std::env::temp_dir().join(format!("crt-f2-{}", std::process::id()));
        std::fs::create_dir_all(root.join("data/json")).unwrap();
        std::fs::create_dir_all(root.join("lang/po")).unwrap();
        let entry = "msgid \"\"\nmsgstr \"Content-Type: text/plain; charset=UTF-8\\n\"\n\
                     \"Content-Transfer-Encoding: 8bit\\n\"\n\n\
                     msgid \"boxer shorts\"\nmsgstr \"번역된 사각팬티\"\n";
        std::fs::write(root.join("lang/po/ko.po"), entry).unwrap();
        let mut languages = Languages::new(&root.join("data/json"), None);
        let (ko, notices) = languages.open(Language::Ko.locale());
        assert!(notices.is_empty() && matches!(ko, Language::Loaded(_)));
        let mut game =
            crate::client::tests::campaign(crate::mission::CampaignRules::default(), None);
        let mut view = View {
            language: ko,
            color: false,
        };
        let mut tongues = Tongues::new(languages, ko);
        for expected in [Language::En, ko, Language::En, ko] {
            flip_language(&mut view, &mut tongues, &mut None, &mut game);
            assert_eq!(view.language, expected);
            assert_eq!(game.export_language(), expected);
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
