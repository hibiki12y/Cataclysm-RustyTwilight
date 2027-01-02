//! Notes, danger marks and the search on the terminal's overmap.
//! A line that the player writes stays here. Only the finished command
//! reaches the game, as in the web client.

use unicode_width::UnicodeWidthStr;

use super::*;
use crate::{
    controls::panels::TEXT_LIMIT,
    map_notes::{MapNote, NoteAction, MAX_DANGER_RADIUS},
    view::{
        fit_name,
        screen::{unprintable, Screen, Span},
    },
};

/// What the terminal asks about the square at the cursor.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ask {
    Note(String),
    Search(String),
    Radius(String),
    Delete,
}

/// BN's keys for a line or a list that the terminal draws itself.
fn opens(ch: char) -> bool {
    matches!(ch, 'N' | 'D' | 'L' | '/')
}

fn note_here<'a>(game: &'a Session<'_>) -> Option<&'a MapNote> {
    game.map_notes.at(game.overmap_center())
}

fn command(game: &Session, action: NoteAction) -> Option<Command> {
    Some(Command::MapNote {
        at: game.overmap_center(),
        action,
    })
}

/// The end of a long line, where the player writes.
fn tail(text: &str, width: usize) -> &str {
    let mut start = 0;
    while text[start..].width() > width {
        start += text[start..].chars().next().map_or(1, char::len_utf8);
    }
    &text[start..]
}

/// The F1 entries of the chart, below the one that travels.
pub(super) fn entries(game: &Session, language: Language) -> Vec<Entry> {
    let note = note_here(game).is_some();
    let any = game.map_notes.iter().next().is_some();
    let journal = game.mission.world.community_enabled() && !game.mission.phase.finished();
    let overlays = game
        .mission
        .world
        .in_wave(crt_core::gates::UI_OVERMAP_OVERLAYS);
    let (wp_ko, wp_en) = if game.overmap_waypoint.is_some() {
        ("커스텀 웨이포인트 해제", "Clear Custom Waypoint")
    } else {
        (
            "커스텀 웨이포인트 활성화/비활성화",
            "Toggle Custom Waypoint",
        )
    };
    [
        ('N', true, "메모 생성/수정", "Create/Edit Note"),
        ('D', note, "메모 삭제", "Delete Note"),
        ('L', any, "메모 리스트", "List Notes"),
        ('/', true, "찾기", "Search"),
        ('E', true, "탐사 완료 설정", "Toggle Explored"),
        ('P', true, "여행 경로 기록/해제", "Mark/unmark Travel Path"),
        ('c', true, wp_ko, wp_en),
        ('M', journal, "임무 보기", "View Missions"),
        ('0', true, "캐릭터를 중심으로", "Center On Character"),
        ('f', true, "빠른 스크롤으로 전환", "Toggle Fast Scroll"),
        ('<', true, "위층", "Floor above"),
        ('>', true, "아래층", "Floor below"),
        ('O', true, "오버레이 설정", "Toggle Overlays"),
        ('A', true, "지형 코드 사용 설정", "Toggle Land Use Codes"),
        ('C', true, "도시 라벨 설정", "Toggle City Labels"),
        ('T', true, "숲속 오솔길 표시", "Toggle Forest Trails"),
        ('H', overlays, "무리 표시 설정", "Toggle Hordes"),
        ('w', overlays, "보이는 날씨 표시", "Toggle Visible Weather"),
    ]
    .into_iter()
    .filter(|&(_, offered, ..)| offered)
    .map(|(key, _, ko, en)| Entry {
        key: key.into(),
        label: language.text(ko, en).into(),
        pick: if opens(key) {
            Pick::Chart(key)
        } else {
            Pick::Cmd(Command::Press {
                key: Input::Char(key),
            })
        },
    })
    .collect()
}

/// Every note, beginning at the one below the cursor.
pub(super) fn notes(game: &Session, language: Language) -> Option<Actions> {
    let center = game.overmap_center();
    let index = game.map_notes.iter().position(|n| n.position() == center);
    let entries: Vec<_> = game
        .map_notes
        .iter()
        .map(|note| {
            let [x, y, z] = note.position();
            let shown = note.shown(language);
            let danger = danger(note, language);
            Entry {
                key: shown.glyph.into(),
                label: format!("({x},{y}) Z{z:+}  {danger}{}", shown.text),
                pick: Pick::Note([x, y, z]),
            }
        })
        .collect();
    (!entries.is_empty()).then(|| Actions {
        title: language.text("L   메모 리스트", "L   LIST NOTES"),
        entries,
        index: index.unwrap_or(0),
    })
}

pub(super) const LIST_KEYS: (&str, &str) = (
    "  Enter 위치로 이동  M 위험 표시  D 삭제  Esc 닫기",
    "  Enter Center  M Mark dangerous  D Delete  Esc Back",
);

fn danger(note: &MapNote, language: Language) -> String {
    note.danger_radius.map_or_else(String::new, |radius| {
        format!("[{} {radius}] ", language.text("위험", "Danger"))
    })
}

impl Keyboard {
    /// None if the key has nothing to do with the notes and the search.
    /// Otherwise the command that it gives, if any.
    pub(super) fn chart_key(
        &mut self,
        key: KeyEvent,
        game: &Session,
        language: Language,
        size: (u16, u16),
    ) -> Option<Option<Command>> {
        if !travel::chart_open(game) {
            self.ask = None;
            return None;
        }
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        if too_small(size) || control && key.code == KeyCode::Char('c') {
            return None;
        }
        if let Some(ask) = self.ask.take() {
            return Some(self.write(ask, key, game));
        }
        if let Some(menu) = &self.actions {
            let radius = |at| game.map_notes.at(at).and_then(|note| note.danger_radius);
            let (at, ask) = match (&menu.entries[menu.index].pick, key.code) {
                (&Pick::Chart(ch), KeyCode::Enter) => {
                    self.actions = None;
                    self.open(ch, game, language);
                    return Some(None);
                }
                (&Pick::Note(at), KeyCode::Enter) => (at, None),
                (&Pick::Note(at), KeyCode::Char('D')) => (at, Some(Ask::Delete)),
                (&Pick::Note(at), KeyCode::Char('M')) => {
                    let old = radius(at).map_or_else(String::new, |r| r.to_string());
                    (at, Some(Ask::Radius(old)))
                }
                _ => return None,
            };
            // The cursor goes to the note first, so the player sees what
            // the question is about.
            self.actions = None;
            self.ask = ask;
            self.answered = Some(Answered::by(key));
            return Some(Some(Command::MapNote {
                at,
                action: NoteAction::Locate {},
            }));
        }
        if let Some(search) = &game.overmap_search {
            let (term, index, count) = search.place();
            let term = term.to_owned();
            let action = match key.code {
                KeyCode::Char('q' | 'Q' | 'p' | 'P') => return None,
                KeyCode::Char('/') if count == 0 => {
                    self.open('/', game, language);
                    return Some(None);
                }
                KeyCode::Tab if count > 0 && key.modifiers.contains(KeyModifiers::SHIFT) => {
                    NoteAction::SearchPrev { term, index }
                }
                KeyCode::Tab if count > 0 => NoteAction::SearchNext { term, index },
                KeyCode::BackTab if count > 0 => NoteAction::SearchPrev { term, index },
                KeyCode::Enter if count > 0 => NoteAction::SearchConfirm { term, index },
                KeyCode::Enter | KeyCode::Esc => NoteAction::SearchCancel { term, index },
                _ => return Some(None),
            };
            return Some(command(game, action));
        }
        match key.code {
            KeyCode::Char(ch) if opens(ch) && travel::plain_press(key) => {
                self.open(ch, game, language);
                Some(None)
            }
            _ => None,
        }
    }

    fn open(&mut self, ch: char, game: &Session, language: Language) {
        let note = note_here(game);
        match ch {
            'N' => {
                let text = note.map_or_else(String::new, |note| note.text.clone());
                self.ask = Some(Ask::Note(text));
            }
            'D' => self.ask = note.map(|_| Ask::Delete),
            'L' => self.actions = notes(game, language),
            _ => self.ask = Some(Ask::Search(String::new())),
        }
    }

    /// One key of an open question or line. It stays open until Enter, Esc
    /// or an answer.
    fn write(&mut self, mut ask: Ask, key: KeyEvent, game: &Session) -> Option<Command> {
        let held = KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER;
        let plain = !key.modifiers.intersects(held);
        let fits: fn(&str) -> bool = match ask {
            Ask::Note(_) | Ask::Delete => |text| text.len() <= TEXT_LIMIT,
            Ask::Search(_) => |term| term.chars().count() <= 80,
            Ask::Radius(_) => |radius| radius.parse::<u8>().is_ok_and(|r| r <= MAX_DANGER_RADIUS),
        };
        let done = match (&mut ask, key.code) {
            (_, KeyCode::Esc) | (Ask::Delete, KeyCode::Char('N')) if plain => None,
            (Ask::Delete, KeyCode::Char('Y')) if plain => note_here(game).and_then(|note| {
                let action = NoteAction::Remove {
                    previous: note.text.clone(),
                    previous_radius: note.danger_radius,
                };
                command(game, action)
            }),
            (Ask::Note(text) | Ask::Search(text) | Ask::Radius(text), code) => {
                match code {
                    KeyCode::Enter if plain => {
                        self.answered = Some(Answered::by(key));
                        return self.finish(ask, game);
                    }
                    KeyCode::Backspace => {
                        text.pop();
                    }
                    KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => text.clear(),
                    KeyCode::Char(ch) if plain && !unprintable(ch) => {
                        text.push(ch);
                        if !fits(text) {
                            text.pop();
                        }
                    }
                    _ => {}
                }
                self.ask = Some(ask);
                return None;
            }
            _ => {
                self.ask = Some(ask);
                return None;
            }
        };
        self.answered = Some(Answered::by(key));
        done
    }

    /// What Enter makes of a line. An empty note asks to delete the old one,
    /// as BN's `create_note` does.
    fn finish(&mut self, ask: Ask, game: &Session) -> Option<Command> {
        let note = note_here(game);
        let action = match ask {
            Ask::Note(text) if text.trim().is_empty() => {
                self.ask = note.map(|_| Ask::Delete);
                return None;
            }
            Ask::Note(text) => {
                let previous = note.map(|note| note.text.clone());
                if previous.as_ref() == Some(&text) {
                    return None;
                }
                NoteAction::Set { previous, text }
            }
            Ask::Search(term) if term.trim().is_empty() => return None,
            Ask::Search(term) => NoteAction::Search { term },
            Ask::Radius(radius) => {
                let note = note?;
                NoteAction::Danger {
                    previous: note.text.clone(),
                    previous_radius: note.danger_radius,
                    radius: radius.parse().ok(),
                }
            }
            Ask::Delete => return None,
        };
        command(game, action)
    }

    /// Put the question or the search on the notice row, and its keys on
    /// the last one. The chart stays in sight between them.
    pub(super) fn draw_ask(&self, screen: &mut Screen, game: &Session, lang: Language) {
        let width = usize::from(screen.cols);
        let line = |label: &str, text: &str| {
            let room = width.saturating_sub(label.width() + 3);
            format!(" {label} {}_", tail(text, room))
        };
        let (text, keys) = match (&self.ask, &game.overmap_search) {
            (Some(Ask::Note(text)), _) => (
                line(lang.text("메모:", "Note:"), text),
                lang.text(
                    " Enter 저장  Ctrl+U 지우기  Esc 취소",
                    " Enter Save  Ctrl+U Clear  Esc Cancel",
                ),
            ),
            (Some(Ask::Search(text)), _) => (
                line(lang.text("단어 검색:", "Search term:"), text),
                lang.text(
                    " Enter 찾기  쉼표(,) 또는  -낱말 제외  Esc 취소",
                    " Enter Search  , for or  -word to exclude  Esc Cancel",
                ),
            ),
            (Some(Ask::Radius(text)), _) => (
                line(
                    lang.text(
                        "위험한 곳으로 표시할 오버맵 범위 ( 0-20 )",
                        "Danger radius in overmap squares? ( 0-20 )",
                    ),
                    text,
                ),
                lang.text(
                    " Enter 확인  빈칸이면 표시 해제  Esc 취소",
                    " Enter Confirm  Empty removes the mark  Esc Cancel",
                ),
            ),
            (Some(Ask::Delete), _) => {
                let note = note_here(game).map(|note| note.shown(lang).text);
                (
                    format!(
                        " {}  {}",
                        lang.text("정말로 삭제하시겠습니까?", "Really delete note?"),
                        note.unwrap_or_default()
                    ),
                    lang.text(
                        " 대문자 Y 예  N / Esc 아니요",
                        " Uppercase Y Yes  N / Esc No",
                    ),
                )
            }
            (None, Some(search)) => {
                let (term, index, count) = search.place();
                let label = lang.text("단어 검색:", "Search term:");
                if count == 0 {
                    (
                        format!(
                            " {label} {term}  {}",
                            lang.text("검색 결과 없음.", "No results found.")
                        ),
                        lang.text(" / 다시 찾기  Esc 닫기", " / Search again  Esc Close"),
                    )
                } else {
                    (
                        format!(" {}/{count}  {label} {term}", index + 1),
                        lang.text(
                            " Tab 다음  Shift+Tab 이전  Enter 이동  Esc 취소",
                            " Tab Next  Shift+Tab Previous  Enter Go  Esc Cancel",
                        ),
                    )
                }
            }
            (None, None) => return,
        };
        let span = |text: &str, fg| {
            vec![Span {
                text: fit_name(text, width),
                fg,
                bg: None,
            }]
        };
        screen.notice = Some(span(&text, Some(11)));
        if let Some(footer) = screen.body.last_mut() {
            footer.line = span(keys, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::travel::tests::Play;
    use super::*;
    use crate::{client::tests::encode, controls::gear_testing::reload};

    const SIZES: [(u16, u16); 3] = [(MIN_COLS, MIN_ROWS), (80, 24), (120, 40)];

    fn chart() -> Play {
        let mut play = Play::new();
        play.press(KeyCode::Char('m'));
        play
    }

    fn write(play: &mut Play, text: &str) {
        for ch in text.chars() {
            play.press(KeyCode::Char(ch));
        }
    }

    fn here(play: &Play) -> Option<&MapNote> {
        note_here(&play.game)
    }

    /// Every size in both languages must show these words.
    fn shows(play: &Play, ko: &str, en: &str) {
        for size in SIZES {
            for language in [Language::Ko, Language::En] {
                let frame = play.frame(language, size);
                assert!(frame.contains(language.text(ko, en)), "{size:?}\n{frame}");
            }
        }
    }

    /// The open list, in the language that opened it.
    fn lists(play: &Play, text: &str) {
        let menu = play.keyboard.actions.as_ref().expect("an open list");
        for size in SIZES {
            let frame = menu.frame(Language::En, size);
            assert!(frame.contains(text), "{size:?}\n{frame}");
            assert!(frame.lines().count() <= usize::from(size.1));
            assert!(frame.lines().all(|l| l.width() <= usize::from(size.0)));
        }
    }

    /// What: a note is written, changed, marked as dangerous and deleted with
    /// the keys of BN alone. Why: the terminal could only see its marks in F1
    /// lists of other clients (#161). How: type on the open chart, read each
    /// frame, and save the game in between. No key may take a turn.
    #[test]
    fn a_note_is_written_changed_and_deleted_with_keys() {
        let mut play = chart();
        let before = play.game.mission.world.elapsed_moves();
        shows(&play, "N 메모", "N note");
        play.press(KeyCode::Char('N'));
        // q, p and r are letters here, not Quit, Save and Restart.
        write(&mut play, "r:quiet place 집");
        shows(&play, "메모: r:quiet place 집_", "Note: r:quiet place 집_");
        shows(&play, "Enter 저장", "Enter Save");
        assert!(here(&play).is_none());
        play.press(KeyCode::Enter);
        assert_eq!(here(&play).unwrap().text, "r:quiet place 집");
        shows(&play, "quiet place 집", "quiet place 집");
        play.game = reload(&play.game);
        assert_eq!(here(&play).unwrap().text, "r:quiet place 집");

        play.keys(&[KeyCode::Char('N'), KeyCode::Backspace, KeyCode::Backspace]);
        play.press(KeyCode::Esc);
        assert_eq!(here(&play).unwrap().text, "r:quiet place 집");
        play.keys(&[KeyCode::Char('N'), KeyCode::Backspace, KeyCode::Backspace]);
        play.press(KeyCode::Enter);
        assert_eq!(here(&play).unwrap().text, "r:quiet place");

        // From a square further away the list leads back to the note.
        play.keys(&[KeyCode::Right, KeyCode::Right]);
        assert!(here(&play).is_none());
        play.press(KeyCode::Char('L'));
        lists(&play, "LIST NOTES");
        lists(&play, "M Mark dangerous");
        play.press(KeyCode::Char('M'));
        shows(&play, "위험한 곳으로", "Danger radius");
        write(&mut play, "25");
        play.press(KeyCode::Enter);
        assert_eq!(here(&play).unwrap().danger_radius, Some(2));
        play.press(KeyCode::Char('L'));
        lists(&play, "[Danger 2] quiet place");

        play.press(KeyCode::Char('D'));
        shows(&play, "정말로 삭제", "Really delete");
        play.press(KeyCode::Char('y'));
        assert!(here(&play).is_some(), "only an uppercase Y deletes");
        play.press(KeyCode::Char('N'));
        assert!(here(&play).is_some());
        play.keys(&[KeyCode::Char('D'), KeyCode::Char('Y')]);
        assert!(here(&play).is_none());
        play.press(KeyCode::Char('L'));
        assert!(play.keyboard.actions.is_none(), "no empty list");
        assert_eq!(play.game.mission.world.elapsed_moves(), before);
        assert!(play.game.scenario_chart_open());
    }

    /// What: `/` finds squares by name, Tab and Shift+Tab step through them,
    /// Enter stays and Esc goes back. Why: the search had no key in the
    /// terminal (#161). How: search for a letter that many names have, then
    /// for words that no name has.
    #[test]
    fn the_search_steps_through_the_known_squares() {
        let mut play = chart();
        play.press(KeyCode::Char('/'));
        write(&mut play, "e");
        shows(&play, "단어 검색: e_", "Search term: e_");
        play.press(KeyCode::Enter);
        let place = |play: &Play| {
            let (_, index, count) = play.game.overmap_search.as_ref().unwrap().place();
            (index, count, play.game.overmap_center())
        };
        let (first, count, at) = place(&play);
        assert!(count > 1, "a new survivor knows more than one square");
        shows(&play, "Tab 다음", "Tab Next");
        play.press(KeyCode::Tab);
        assert_ne!(place(&play), (first, count, at));
        play.press(KeyCode::BackTab);
        assert_eq!(place(&play), (first, count, at));
        play.press(KeyCode::Tab);
        let chosen = play.game.overmap_center();
        play.press(KeyCode::Enter);
        assert!(play.game.overmap_search.is_none());
        assert_eq!(play.game.overmap_center(), chosen);

        play.press(KeyCode::Char('/'));
        write(&mut play, "zzzz");
        play.press(KeyCode::Enter);
        shows(&play, "검색 결과 없음.", "No results found.");
        play.press(KeyCode::Esc);
        assert!(play.game.overmap_search.is_none());
        assert!(play.game.scenario_chart_open());
        assert_eq!(play.game.overmap_center(), chosen);
    }

    /// What: F1 on the chart names every key and opens the same lines. Why:
    /// the footer has no room for all keys. How: open F1, choose the note,
    /// and write one.
    #[test]
    fn f1_names_the_keys_of_the_chart() {
        let mut play = chart();
        play.press(KeyCode::F(1));
        let keys: Vec<_> = {
            let menu = play.keyboard.actions.as_ref().unwrap();
            menu.entries.iter().map(|entry| entry.key.clone()).collect()
        };
        assert_eq!(keys[..3], ["W", "N", "/"], "{keys:?}");
        for key in [
            "E", "P", "c", "O", "A", "C", "T", "H", "w", "<", ">", "0", "f",
        ] {
            assert!(keys.iter().any(|k| k == key), "{key} in {keys:?}");
        }
        play.keys(&[KeyCode::Down, KeyCode::Enter]);
        write(&mut play, "here");
        play.press(KeyCode::Enter);
        assert_eq!(here(&play).unwrap().text, "here");
    }

    /// What: F2 keeps the list of notes and translates it. Why: the change of
    /// the language put the list of actions in its place. How: write a note,
    /// open the list and change the language.
    #[test]
    fn f2_keeps_the_list_of_notes() {
        let mut play = chart();
        play.press(KeyCode::Char('N'));
        write(&mut play, "here");
        play.keys(&[KeyCode::Enter, KeyCode::Char('L')]);
        let mut view = View {
            language: Language::Ko,
            color: false,
        };
        let mut tongues = Tongues::new(Languages::new("".as_ref(), None), view.language);
        flip_language(
            &mut view,
            &mut tongues,
            &mut play.keyboard.actions,
            &mut play.game,
        );
        let menu = play.keyboard.actions.as_ref().unwrap();
        assert!(menu.is_notes());
        assert!(menu.title.contains("LIST NOTES"));
    }

    /// What: the marks are on the terminal's chart and not on the one that a
    /// spectator gets. Why: notes belong to the player. How: compare the
    /// public screen before and after a note, and look for its sign.
    #[test]
    fn the_marks_stay_out_of_the_public_screen() {
        let mut play = chart();
        let public = |play: &Play| {
            let status = crate::client::status::Status::default();
            crate::view::snapshot::Snapshot::new(&play.game, status, Language::En).screen
        };
        play.press(KeyCode::Right);
        let before = public(&play);
        play.press(KeyCode::Char('N'));
        write(&mut play, "%:shop");
        play.press(KeyCode::Enter);
        // The cursor covers a sign, so look from the next square.
        play.press(KeyCode::Left);
        for size in SIZES {
            assert!(play.frame(Language::En, size).contains('%'));
        }
        play.press(KeyCode::Right);
        assert_eq!(public(&play), before);
        let saved = encode(&play.game);
        play.keys(&[KeyCode::Char('/'), KeyCode::Char('x')]);
        assert_eq!(
            encode(&play.game),
            saved,
            "a line is not a part of the game"
        );
    }

    /// What: toggling the custom overmap waypoint with `c` renders the marker,
    /// legend entry, status coordinates, and map sidebar indicator (including
    /// vertical `^`/`v` arrows for other floors), switches the F1 hint to
    /// clear, fits both `56x21` and `80x24` in KO/EN, and stays out of the
    /// public spectator chart. Why: `overmap_waypoint` was stored on `c` but
    /// never rendered on the terminal client (GH-594). How: toggle `c` on a
    /// tutorial chart, inspect colored and plain frames before/after and across
    /// floors, compare `Snapshot::screen`, then close to the map and clear `c`.
    #[test]
    fn custom_waypoint_renders_on_terminal_chart_and_stays_private() {
        let mut play = chart();
        let public = |play: &Play| {
            let status = crate::client::status::Status::default();
            crate::view::snapshot::Snapshot::new(&play.game, status, Language::En).screen
        };
        let colored = |play: &Play, lang: Language, (cols, rows): (u16, u16)| {
            View {
                language: lang,
                color: true,
            }
            .frame(&play.game, cols, rows)
        };
        let [px, py, pz] = play.game.overmap_player();
        play.keys(&[KeyCode::Right, KeyCode::Right]);
        let target = [px + 2, py, pz];
        let public_off = public(&play);
        play.press(KeyCode::Left);
        let ansi_off_80 = colored(&play, Language::En, (80, 24));
        play.press(KeyCode::Right);

        assert!(entries(&play.game, Language::En)
            .iter()
            .any(|e| e.key == "c" && e.label == "Toggle Custom Waypoint"));

        play.press(KeyCode::Char('c'));
        assert_eq!(play.game.overmap_waypoint, Some(target));
        assert!(entries(&play.game, Language::En)
            .iter()
            .any(|e| e.key == "c" && e.label == "Clear Custom Waypoint"));
        assert!(entries(&play.game, Language::Ko)
            .iter()
            .any(|e| e.key == "c" && e.label == "커스텀 웨이포인트 해제"));

        // Cursor on waypoint gives immediate feedback; moving left reveals `*`.
        for lang in [Language::Ko, Language::En] {
            for size in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let frame = play.frame(lang, size);
                assert!(
                    frame.lines().all(|l| l.width() <= usize::from(size.0)),
                    "{lang:?} {size:?}\n{frame}"
                );
                assert!(
                    frame.contains(lang.text("웨이포인트", "Waypoint")),
                    "{lang:?} {size:?}\n{frame}"
                );
                let wp = format!(
                    "* {} ({},{}) Z{:+}",
                    lang.text("목표", "WP"),
                    target[0],
                    target[1],
                    target[2]
                );
                assert!(
                    frame.contains(&wp),
                    "{lang:?} {size:?} missing {wp:?}\n{frame}"
                );
                assert!(
                    frame.lines().skip(4).any(|l| l.contains('*')),
                    "{lang:?} {size:?} missing '*' marker on cursor\n{frame}"
                );
            }
        }
        assert_eq!(public(&play), public_off);
        play.press(KeyCode::Left);
        assert_ne!(colored(&play, Language::En, (80, 24)), ansi_off_80);

        // Other-floor waypoint directly above or below the player uses `^` / `v`.
        play.press(KeyCode::Char('0'));
        for (dz, glyph, ko_label, en_label) in [
            (1, '^', "웨이포인트(위)", "Waypoint above"),
            (-1, 'v', "웨이포인트(아래)", "Waypoint below"),
        ] {
            play.game.overmap_waypoint = Some([px, py, pz + dz]);
            for lang in [Language::Ko, Language::En] {
                let frame = play.frame(lang, (MIN_COLS, MIN_ROWS));
                assert!(
                    frame.contains(lang.text(ko_label, en_label)),
                    "{lang:?} dz={dz}\n{frame}"
                );
                assert!(
                    frame
                        .lines()
                        .skip(4)
                        .any(|l| l.split_once("   ").map_or(l, |(g, _)| g).contains(glyph)),
                    "{lang:?} dz={dz} missing {glyph:?} in grid\n{frame}"
                );
            }
        }

        // Closing the chart keeps the waypoint visible in the map sidebar HUD.
        play.game.overmap_waypoint = Some(target);
        play.press(KeyCode::Esc);
        assert!(!play.game.scenario_chart_open());
        for lang in [Language::Ko, Language::En] {
            for size in [(MIN_COLS, MIN_ROWS), (80, 24)] {
                let frame = play.frame(lang, size);
                assert!(
                    frame.lines().all(|l| l.width() <= usize::from(size.0)),
                    "map {lang:?} {size:?}\n{frame}"
                );
                let wp = format!(
                    "* {} ({},{}) Z{:+}",
                    lang.text("목표", "WP"),
                    target[0],
                    target[1],
                    target[2]
                );
                assert!(
                    frame.contains(&wp),
                    "map {lang:?} {size:?} missing {wp:?}\n{frame}"
                );
            }
        }

        // Pressing `c` again from any cursor clears the waypoint and indicators.
        play.keys(&[KeyCode::Char('m'), KeyCode::Char('c')]);
        assert_eq!(play.game.overmap_waypoint, None);
        let cleared = play.frame(Language::En, (80, 24));
        assert!(!cleared.contains("Waypoint") && !cleared.contains("* WP ("));
    }
}
