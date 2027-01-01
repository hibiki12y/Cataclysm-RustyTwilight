//! Terminal controls for the same owner-only trip as the web client.
//! The desk owns the route. No key here moves the survivor directly.

use super::*;
use crate::{
    client::walk::Walk,
    map_notes::NoteAction,
    messages::Message,
    view::{panels::wrap, screen::Span},
};

/// Whether the chart is in sight and no question covers it.
pub(super) fn chart_open(game: &Session) -> bool {
    game.scenario_chart_open()
        && !game.map_travel.confirm
        && game.question.is_none()
        && !game.start_menu_visible()
}

/// An F1 choice records the same cursor and preview revision as a typed W.
pub(super) fn preview(game: &Session) -> Option<Command> {
    (chart_open(game) && game.overmap_search.is_none()).then(|| Command::MapNote {
        at: game.overmap_center(),
        action: NoteAction::Travel {
            serial: game.map_travel.serial,
        },
    })
}

pub(super) fn plain_press(key: KeyEvent) -> bool {
    key.kind == KeyEventKind::Press
        && !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

pub(super) enum Question {
    Depart { at: [i32; 3], serial: u32 },
    Stop { serial: u32, text: Message },
}

impl Keyboard {
    pub(super) fn travel_question(&self, game: &Session) -> Option<Question> {
        if game.map_travel.confirm {
            return Some(Question::Depart {
                at: game.overmap_center(),
                serial: game.map_travel.serial,
            });
        }
        self.walk
            .as_ref()?
            .stop_question()
            .map(|asked| Question::Stop {
                serial: asked.serial,
                text: asked.text.clone(),
            })
    }

    pub(super) fn travel_answer(
        &mut self,
        question: Question,
        key: KeyEvent,
        size: (u16, u16),
    ) -> Option<Command> {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL)
            || matches!(key.code, KeyCode::Char('q' | 'Q')) && plain_press(key)
        {
            return Some(Command::Quit {});
        }
        if !plain_press(key) || too_small(size) {
            return None;
        }
        let yes = match key.code {
            KeyCode::Left | KeyCode::Right | KeyCode::Char('4' | '6' | 'h' | 'l') => {
                self.travel_yes = !self.travel_yes;
                return None;
            }
            KeyCode::Char('Y') => true,
            KeyCode::Esc | KeyCode::Char('N') => false,
            KeyCode::Enter => self.travel_yes,
            _ => return None,
        };
        self.travel_yes = false;
        self.answered = Some(Answered::by(key));
        Some(match question {
            Question::Depart { at, serial } => Command::MapNote {
                at,
                action: NoteAction::TravelAnswer { serial, yes },
            },
            Question::Stop { serial, .. } => Command::AnswerStop { serial, yes },
        })
    }

    /// Poll up to the existing route deadline. A preview, an obscured
    /// screen or a suspended trip waits for input instead of spending time.
    pub(super) fn stride_delay(
        &self,
        game: &Session,
        slots: &Slots,
        size: (u16, u16),
        now: Instant,
    ) -> Option<Duration> {
        if too_small(size)
            || self.actions.is_some()
            || slots.selected.is_some()
            || game.question.is_some()
            || game.map_travel.confirm
        {
            return None;
        }
        if game.autodriving().is_some() {
            return Some(TICK);
        }
        let walk = self.walk.as_ref().filter(|walk| walk.is_chart_walk())?;
        Some(walk.due?.saturating_duration_since(now))
    }

    pub(super) fn play_frame(&self, view: &View, game: &Session, cols: u16, rows: u16) -> String {
        let lang = view.language;
        if let Some(question) = self.travel_question(game) {
            let mut lines = vec![String::new()];
            let escape = match question {
                Question::Depart { .. } => {
                    lines.push(
                        lang.text(
                            "목적지까지 이동하시겠습니까?",
                            "Travel to this destination?",
                        )
                        .into(),
                    );
                    lines.push(lang.travel_destination(&game.map_travel.path));
                    if game.map_travel.overburdened {
                        lines.push(
                            lang.text(
                                "과적 상태입니다. 걸으면 통증이 생길 수 있습니다.",
                                "You are overburdened. Walking may be painful.",
                            )
                            .into(),
                        );
                    }
                    lang.text("Esc 취소", "Esc Cancel")
                }
                Question::Stop { text, .. } => {
                    lines.extend(wrap(text.text(lang), usize::from(cols)));
                    lang.text("Esc 계속 이동", "Esc Continue")
                }
            };
            lines.push(String::new());
            for (yes, label) in [
                (true, lang.text("Y 예", "Y Yes")),
                (false, lang.text("N 아니요", "N No")),
            ] {
                let pointer = if self.travel_yes == yes { '>' } else { ' ' };
                lines.push(format!("{pointer} {label}"));
            }
            lines.push(format!(
                "{}  {escape}",
                lang.text(
                    "← → 선택  Enter 확인  대문자 Y/N",
                    "← → Choose  Enter Confirm  Uppercase Y/N"
                )
            ));
            return lines.join("\n");
        }
        if Walk::shown(self.walk.as_ref()).is_some_and(Walk::is_chart_walk) {
            let mut screen = view.screen(game, cols, rows);
            // Keep the clock, health and notices visible. During the trip
            // the bottom row explains the available stop and save keys.
            if let Some(footer) = screen.body.last_mut() {
                footer.line = vec![Span {
                    text: lang
                        .text(
                            " 자동 이동 중   Esc 중지 확인   P 저장   Q 종료",
                            " Auto-move   Esc to cancel   P save   Q quit",
                        )
                        .into(),
                    fg: None,
                    bg: None,
                }];
            }
            return screen.render(view.color);
        }
        if chart_open(game) && (self.ask.is_some() || game.overmap_search.is_some()) {
            let mut screen = view.screen(game, cols, rows);
            self.draw_ask(&mut screen, game, lang);
            return screen.render(view.color);
        }
        view.frame(game, cols, rows)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::client::{
        status::Status,
        tests::{encode, shelter, window_shelter, Table},
        Refused,
    };
    use crate::view::snapshot::Snapshot;
    use unicode_width::UnicodeWidthStr;

    const SIZE: (u16, u16) = (MIN_COLS, MIN_ROWS);
    const W: KeyCode = KeyCode::Char('W');
    const Y: KeyCode = KeyCode::Char('Y');
    const N: KeyCode = KeyCode::Char('N');

    pub(in crate::terminal) struct Play {
        pub game: Session<'static>,
        pub table: Table,
        pub keyboard: Keyboard,
    }

    impl Play {
        pub fn new() -> Self {
            Self::from_game(shelter())
        }

        fn from_game(game: Session<'static>) -> Self {
            Self {
                table: Table::new(&game),
                game,
                keyboard: Keyboard::default(),
            }
        }

        pub fn apply(&mut self, cmd: Command) -> Reply {
            self.table.with_storage(|slots, _, storage| {
                client::apply(
                    cmd,
                    &mut self.game,
                    Desk {
                        slots,
                        walk: &mut self.keyboard.walk,
                        storage,
                    },
                )
            })
        }

        pub fn command(&mut self, event: KeyEvent, size: (u16, u16)) -> Option<Command> {
            self.keyboard
                .command(
                    event,
                    Duration::from_millis(300),
                    |_| Ok(None),
                    &self.game,
                    Language::En,
                    size,
                )
                .unwrap()
        }

        pub fn press(&mut self, code: KeyCode) {
            let key = KeyEvent::new(code, KeyModifiers::NONE);
            if let Some(cmd) = self.command(key, SIZE) {
                let reply = self.apply(cmd);
                assert!(matches!(reply, Reply::Done), "{code:?} returned {reply:?}");
            }
        }

        pub fn keys(&mut self, keys: &[KeyCode]) {
            for &key in keys {
                self.press(key)
            }
        }

        pub fn wait(&self, now: Instant) -> Option<Duration> {
            self.keyboard
                .stride_delay(&self.game, &self.table.slots, SIZE, now)
        }

        pub fn frame(&self, language: Language, size: (u16, u16)) -> String {
            let frame = self.keyboard.play_frame(
                &View {
                    language,
                    color: false,
                },
                &self.game,
                size.0,
                size.1,
            );
            assert!(frame.lines().count() <= usize::from(size.1), "{frame}");
            for line in frame.lines() {
                assert!(line.width() <= usize::from(size.0), "{line:?}");
            }
            frame
        }
    }

    /// Use the same input path as the terminal. Two capital Ws at a known
    /// road must preview and ask before Y starts a walk without taking a turn.
    #[test]
    fn a_terminal_walk_starts_only_after_a_preview_and_an_answer() {
        let mut play = Play::from_game(window_shelter());
        let before = encode(&play.game);
        play.keys(&[KeyCode::Char('m'), KeyCode::Down]);
        let destination = play.game.overmap_center();
        let public = Snapshot::new(&play.game, Status::default(), Language::En).screen;
        play.press(W);
        assert_eq!(play.game.map_travel.path, [destination]);
        assert!(!play.game.map_travel.confirm);
        assert_eq!(play.wait(Instant::now()), None);
        for size in [SIZE, (80, 24)] {
            for language in [Language::Ko, Language::En] {
                let frame = play.frame(language, size);
                assert!(
                    frame.contains(language.text("W 출발 확인", "W Confirm")),
                    "{frame}"
                );
                assert!(frame.contains(language.text("1칸", "1 tile")));
                assert!(frame.lines().any(|line| line.contains('X')));
            }
        }
        assert_eq!(
            public,
            Snapshot::new(&play.game, Status::default(), Language::En).screen
        );
        play.press(W);
        assert!(play.game.map_travel.confirm);
        assert!(play.keyboard.walk.is_none());
        for size in [SIZE, (80, 24)] {
            for language in [Language::Ko, Language::En] {
                assert!(play.frame(language, size).contains("> N"));
            }
        }
        play.press(Y);
        assert_eq!(play.game.mode, Mode::Move);
        assert_eq!(play.wait(Instant::now()), Some(Duration::ZERO));
        assert!(before == encode(&play.game));

        let mut manual = window_shelter();
        let mut table = Table::new(&manual);
        let mut count = 0;
        while let Some(walk) = &play.keyboard.walk {
            count += 1;
            assert!(count < 60);
            let step = walk.next(&play.game).unwrap();
            assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
            table.press(Input::Char(step), &mut manual);
        }
        assert!(count > 1);
        assert_eq!(play.game.overmap_player(), destination);
        assert_eq!(play.wait(Instant::now()), None);
        manual.observe_message(crate::messages::Message::new(
            crate::view::marks::Tone::Info,
            "목적지에 도착했습니다.",
            "You have reached your destination.",
        ));
        assert!(encode(&play.game) == encode(&manual));
    }

    /// A hidden screen or an unrelated key cannot agree to a trip. Exercise
    /// the F1 action and the arrows too, including the default No after Esc.
    #[test]
    fn chart_keys_do_not_escape_the_confirmation() {
        let mut play = Play::new();
        // On Wave 18+, `w` toggles visible weather (`TOGGLE_OVERMAP_WEATHER`),
        // so pan north with the arrow key (mapped to `8` in `Mode::Overmap`).
        play.keys(&[KeyCode::Char('m'), KeyCode::Down, KeyCode::Up]);
        // The open map is saved. Its private preview and questions are not.
        let before = encode(&play.game);
        assert_eq!(play.game.overmap_center(), play.game.overmap_player());
        play.keys(&[KeyCode::Down, KeyCode::Char('>'), W]);
        assert!(play
            .frame(Language::En, SIZE)
            .contains("No route to that destination."));
        play.keys(&[KeyCode::Char('<'), KeyCode::F(1)]);
        assert_eq!(play.keyboard.actions.as_ref().unwrap().entries[0].key, "W");
        play.press(KeyCode::Enter);
        assert!(!play.game.map_travel.confirm);
        let repeat = |code| KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Repeat);
        assert!(play.command(repeat(W), SIZE).is_none());
        play.keys(&[KeyCode::F(1), KeyCode::Enter]);
        assert!(play.game.map_travel.confirm);
        for key in [
            KeyCode::Char('y'),
            KeyCode::Char('n'),
            KeyCode::F(1),
            W,
            KeyCode::Char(' '),
        ] {
            assert!(play
                .command(KeyEvent::new(key, KeyModifiers::NONE), SIZE)
                .is_none());
        }
        assert!(play
            .command(KeyEvent::new(Y, KeyModifiers::CONTROL), SIZE)
            .is_none());
        assert!(play
            .command(KeyEvent::new(Y, KeyModifiers::NONE), (40, 10))
            .is_none());
        assert!(play.command(repeat(Y), SIZE).is_none());
        assert!(play.keyboard.actions.is_none());
        play.press(KeyCode::Left);
        assert!(play.frame(Language::En, SIZE).contains("> Y"));
        for key in [KeyCode::Esc, N, KeyCode::Enter] {
            play.press(key);
            assert_eq!(play.game.mode, Mode::Overmap);
            assert!(!play.game.map_travel.confirm);
            assert_eq!(play.game.map_travel.path, [play.game.overmap_center()]);
            play.press(W);
            assert!(play.frame(Language::Ko, SIZE).contains("> N"));
        }
        assert!(before == encode(&play.game));
        play.keys(&[KeyCode::Right, KeyCode::Enter]);
        assert!(play.keyboard.walk.is_some());
        assert!(play.command(repeat(KeyCode::Enter), SIZE).is_none());
    }

    /// Keep the timer tied to the current walk. A stop question and a menu
    /// both freeze it. A preview and an old timer can never move the player.
    #[test]
    fn the_timer_waits_for_an_uncovered_route_and_stops_on_cancel() {
        let mut play = Play::new();
        play.keys(&[KeyCode::Char('m'), KeyCode::Down, W, W, Y]);
        play.press(KeyCode::Char('y'));
        assert!(
            play.keyboard.walk.is_some(),
            "a held answer interrupted the walk"
        );
        assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
        let due = play.keyboard.walk.as_ref().unwrap().due.unwrap();
        let wait = Duration::from_millis(50);
        assert_eq!(play.wait(due - wait), Some(wait));
        assert_eq!(play.wait(due), Some(Duration::ZERO));
        assert_eq!(
            play.keyboard
                .stride_delay(&play.game, &play.table.slots, (40, 10), due),
            None
        );
        play.table.slots.select(Some(0));
        assert_eq!(play.wait(due), None);
        play.table.slots.select(None);
        play.press(KeyCode::F(1));
        assert_eq!(play.wait(due), None);
        play.press(KeyCode::Esc);
        let spent = |game: &Session| {
            (
                game.commands().to_owned(),
                game.mission.world.elapsed_moves(),
            )
        };
        let after_step = spent(&play.game);
        for answer in [N, KeyCode::Enter, KeyCode::Esc] {
            play.press(KeyCode::Esc);
            assert_eq!(play.wait(due), None);
            assert!(play.frame(Language::En, SIZE).contains("Cancel Auto-move?"));
            assert!(play.frame(Language::Ko, SIZE).contains("자동 이동을 취소"));
            assert!(matches!(play.apply(Command::Stride {}), Reply::Ignored));
            play.press(answer);
            assert_eq!(play.wait(Instant::now()), Some(Duration::ZERO));
        }
        let released =
            KeyEvent::new_with_kind(KeyCode::Esc, KeyModifiers::NONE, KeyEventKind::Release);
        assert!(play.command(released, SIZE).is_none());
        play.keys(&[KeyCode::Esc, Y, KeyCode::Char('y')]);
        assert_eq!(play.wait(Instant::now()), None);
        assert!(play.keyboard.walk.is_none());
        assert_eq!(after_step, spent(&play.game));
        let told = play.game.visible_messages().next().unwrap().1;
        assert_eq!(told.message.text(Language::En), "Auto-move canceled.");
    }

    /// What: the terminal goes on with a trip once the messages or the help are
    /// closed. Why: both are windows of the game here and used to end it. How:
    /// open them on the way. The timer stops, the footer of the trip makes way
    /// for the window, and Esc closes the window without a question.
    #[test]
    fn the_timer_goes_on_after_the_messages_and_the_help() {
        let mut play = Play::new();
        play.keys(&[KeyCode::Char('m'), KeyCode::Down, W, W, Y]);
        assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
        for id in ["messages", "help"] {
            assert!(play.frame(Language::En, SIZE).contains("Auto-move"));
            let open = Command::Panel { id: id.into() };
            assert!(matches!(play.apply(open), Reply::Done));
            assert_eq!(play.game.panel().unwrap().id, id);
            assert_eq!(play.wait(Instant::now()), None);
            assert!(!play.frame(Language::En, SIZE).contains("Auto-move"));
            play.press(KeyCode::Esc);
            assert_eq!(play.game.mode, Mode::Move);
            assert_eq!(play.wait(Instant::now()), Some(Duration::ZERO));
            assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
        }
    }

    /// BN's pause keys ask as Esc does. Meet a zombie on the way with safe
    /// mode off: the next strides must first say that it came into sight and
    /// then that it is close, in both languages at the smallest size, without
    /// a turn. No walks one step, and Yes to a later question stops.
    #[test]
    fn pause_and_a_close_enemy_ask_to_cancel_the_trip() {
        let mut play = Play::new();
        play.game.safe_mode.enabled = false;
        play.keys(&[KeyCode::Char('m'), KeyCode::Down, W, W, Y]);
        assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
        let paused = encode(&play.game);
        for key in ['.', '5'] {
            play.press(KeyCode::Char(key));
            assert_eq!(play.wait(Instant::now()), None);
            assert!(play
                .frame(Language::En, SIZE)
                .contains("Confirm: Cancel Auto-move?"));
            assert!(play
                .frame(Language::Ko, SIZE)
                .contains("확인: 자동 이동을 취소합니까?"));
            play.press(KeyCode::Enter);
            assert!(play.wait(Instant::now()).is_some());
        }
        assert!(paused == encode(&play.game));

        let world = &mut play.game.mission.world;
        let here = world.player();
        let way = play.keyboard.walk.as_ref().unwrap();
        let near = (0..world.map().width() * world.map().height())
            .map(|i| crt_core::Point {
                x: i % world.map().width(),
                y: i / world.map().width(),
            })
            .find(|&p| {
                (2..5).contains(&here.x.abs_diff(p.x).max(here.y.abs_diff(p.y)))
                    && world.can_see(p)
                    && world.scenario_walkable(p)
                    && way.steps.iter().all(|&(_, at)| at != p)
            })
            .unwrap();
        world.spawn_tutorial_zombie(near).unwrap();
        let met = encode(&play.game);
        // It has just come into sight.
        assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
        let frame = play.frame(Language::En, SIZE);
        assert!(frame.contains("zombie spotted!"), "{frame}");
        play.press(N);
        assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
        assert_eq!(play.wait(Instant::now()), None);
        let frame = play.frame(Language::En, SIZE);
        assert!(
            frame.contains("The zombie is dangerously close!"),
            "{frame}"
        );
        assert!(frame.contains("Cancel Auto-move?"), "{frame}");
        let frame = play.frame(Language::Ko, SIZE);
        assert!(frame.contains("위험할 정도로 가깝습니다!"), "{frame}");
        assert!(met == encode(&play.game));
        // Another key than before, which could still be held.
        play.press(KeyCode::Enter);
        let moves = play.game.mission.world.elapsed_moves();
        assert!(matches!(play.apply(Command::Stride {}), Reply::Done));
        assert!(play.game.mission.world.elapsed_moves() > moves);
        play.press(KeyCode::Char('.'));
        play.press(Y);
        assert!(play.keyboard.walk.is_none());
    }

    /// A mouse preview belongs to the window that created it. Neither it
    /// nor an unrelated local timer authorizes a terminal overmap stride.
    #[test]
    fn a_local_preview_does_not_start_terminal_travel() {
        let mut play = Play::new();
        let here = play.game.mission.world.player();
        let mut local = crt_core::Direction::ALL
            .into_iter()
            .filter_map(|dir| here.neighbor(dir))
            .find_map(|at| Walk::plan(&play.game, at))
            .unwrap();
        let now = Instant::now();
        for due in [None, Some(now)] {
            local.due = due;
            play.keyboard.walk = Some(local);
            assert_eq!(play.wait(now), None);
            local = play.keyboard.walk.take().unwrap();
        }
    }

    /// Close the next square while the stop dialog is up. Continuing must
    /// pass through the same safety check as a web stride, without a bump.
    #[test]
    fn continuing_a_walk_rechecks_the_next_square() {
        let mut play = Play::new();
        play.keys(&[KeyCode::Char('m'), KeyCode::Down, W, W, Y, KeyCode::Esc]);
        let next = play
            .keyboard
            .walk
            .as_ref()
            .unwrap()
            .next(&play.game)
            .unwrap();
        let direction = crate::controls::direction_for_key(next).unwrap();
        let world = &mut play.game.mission.world;
        let zone = world.active_zone().to_owned();
        let at = world.player().neighbor(direction).unwrap();
        world.place_test_terrain(&zone, at, "t_wall").unwrap();
        play.press(N);
        let Reply::Refused(reason) = play.apply(Command::Stride {}) else {
            panic!("blocked step")
        };
        assert_eq!(reason.kind, Refused::WalkStopped);
        assert_eq!(play.game.mission.world.elapsed_moves(), 0);
        assert!(play.game.commands().is_empty());
        assert!(play.keyboard.walk.is_none());
    }
}
