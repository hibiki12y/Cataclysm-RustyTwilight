//! BN's three pages for a new world, worldfactory.cpp: the mods, the options
//! and the name. A page is a state that a key changes and that draws itself,
//! so nothing here needs a terminal.

mod finish;
mod mods;
mod options;

use std::collections::BTreeSet;

use crossterm::event::KeyCode;
use crt_core::{
    mods::ModIndex,
    setup::{check_mods, mod_entries, Bilingual, ModEntry, ModTab, WorldOption, WorldSetup},
};
use unicode_width::UnicodeWidthStr;

use super::{
    canvas::{wrap, Canvas, Spans, CYAN, LIGHT_GRAY, LIGHT_GREEN, LIGHT_RED, WHITE, YELLOW},
    line::Line,
};
use crate::view::Language;

/// The narrowest window of BN.
const WIDTH: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Mods,
    Options,
    Finish,
}

/// What a yes means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    Abort,
    Finish,
}

/// A window over the page.
enum Popup {
    /// Up and down scroll it, any other key closes it.
    Text {
        text: Bilingual,
        top: usize,
    },
    Question(Ask, Bilingual),
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Stay,
    /// The player gave the world up.
    Quit,
    /// [`Pages::setup`] is the world of the player.
    Done,
}

pub struct Pages<'i> {
    index: &'i ModIndex,
    entries: Vec<ModEntry>,
    setup: WorldSetup,
    language: Language,
    rolls: fn() -> u64,
    page: Page,
    popup: Option<Popup>,
    // The page of the mods.
    /// Whether the keys belong to the load order, not to the list.
    ordering: bool,
    tab: ModTab,
    listed: usize,
    ordered: usize,
    filter: String,
    /// The new filter while the player types it, and the one before it.
    filtering: Option<(Line, String)>,
    obsolete: bool,
    // The page of the options.
    options: Vec<WorldOption>,
    /// The open parts by their ids. BN starts with all of them closed.
    open: BTreeSet<&'static str>,
    option: usize,
    number: Option<Line>,
    // The last page.
    name: Line,
}

/// The place of a page on the screen.
#[derive(Clone, Copy)]
struct Area {
    /// The columns between the borders.
    left: usize,
    right: usize,
    height: usize,
}

impl<'i> Pages<'i> {
    /// `setup` holds what the command line chose already. Without mods the
    /// list starts with the default mods of BN.
    pub fn new(
        index: &'i ModIndex,
        setup: WorldSetup,
        language: Language,
        rolls: fn() -> u64,
    ) -> Self {
        let wanted = match setup.mods.as_slice() {
            [] => index.preselected(),
            mods => mods,
        };
        let mut pages = Self {
            index,
            entries: mod_entries(index),
            language,
            rolls,
            page: Page::Mods,
            popup: None,
            ordering: false,
            tab: ModTab::Default,
            listed: 0,
            ordered: 0,
            filter: String::new(),
            filtering: None,
            obsolete: false,
            options: vec![],
            open: BTreeSet::new(),
            option: 0,
            number: None,
            name: Line::new(
                setup.name.as_deref().unwrap_or_default(),
                crt_core::setup::MAX_WORLD_NAME,
            ),
            setup: WorldSetup {
                mods: vec![],
                ..setup.clone()
            },
        };
        pages.fill(wanted);
        pages
    }

    /// The world as the player left it.
    pub fn setup(self) -> WorldSetup {
        self.setup
    }

    pub fn language(&self) -> Language {
        self.language
    }

    pub fn set_language(&mut self, language: Language) {
        self.language = language;
    }

    fn text<'t>(&self, text: &'t Bilingual) -> &'t str {
        self.language.text(&text.ko, &text.en)
    }

    fn say(&mut self, text: Bilingual) {
        self.popup = Some(Popup::Text { text, top: 0 });
    }

    fn ask_abort(&mut self) {
        let text = Bilingual::new(
            "월드맵 생성을 종료합니까?",
            "Do you want to abort World Generation?",
        );
        self.popup = Some(Popup::Question(Ask::Abort, text));
    }

    pub fn press(&mut self, key: KeyCode) -> Step {
        match self.popup.take() {
            Some(Popup::Text { text, top }) => {
                let top = match key {
                    KeyCode::Down => top + 1,
                    KeyCode::PageDown => top + 10,
                    KeyCode::Up => top.saturating_sub(1),
                    KeyCode::PageUp => top.saturating_sub(10),
                    _ => return Step::Stay,
                };
                self.popup = Some(Popup::Text { text, top });
                Step::Stay
            }
            Some(Popup::Question(ask, text)) => match key {
                KeyCode::Char('y' | 'Y') => self.answered(ask),
                KeyCode::Char('n' | 'N' | 'q' | 'Q') | KeyCode::Esc => Step::Stay,
                _ => {
                    self.popup = Some(Popup::Question(ask, text));
                    Step::Stay
                }
            },
            None => {
                match self.page {
                    Page::Mods => self.press_mods(key),
                    Page::Options => self.press_options(key),
                    Page::Finish => self.press_finish(key),
                }
                Step::Stay
            }
        }
    }

    fn answered(&mut self, ask: Ask) -> Step {
        if ask == Ask::Abort {
            return Step::Quit;
        }
        if self.finish() {
            Step::Done
        } else {
            Step::Stay
        }
    }

    /// Leave the mods. The options need to know what the mods of the world
    /// fix, so an unusable list stays here.
    fn open_options(&mut self) {
        let mods = &self.setup.mods;
        if mods.is_empty() {
            return self.say(Bilingual::new(
                "핵심 게임 데이터가 없는 월드는 시작할 수 없습니다",
                "A world cannot start without the core game data.",
            ));
        }
        if let Err(why) = check_mods(self.index, mods) {
            return self.say(why);
        }
        let ids: Vec<_> = mods.iter().map(String::as_str).collect();
        let under = match self.index.resolve_existing(&ids) {
            Ok(plan) => plan.options().map_err(|e| format!("{e:#}")),
            Err(misfit) => Err(format!("{misfit}")),
        };
        match under {
            Ok(under) => {
                self.options = crt_core::setup::world_options(&under);
                self.option = 0;
                self.page = Page::Options;
            }
            Err(why) => self.say(Bilingual::new(
                format!("모드의 설정을 읽을 수 없습니다: {why}"),
                format!("Cannot read the options of the mods: {why}"),
            )),
        }
    }

    /// The page in the look of BN: in the middle, at least 80 columns wide.
    pub fn draw(&self, cols: usize, rows: usize) -> Canvas {
        let mut canvas = Canvas::new(cols, rows);
        let width = WIDTH.max(cols / 2).min(cols);
        let left = (cols - width) / 2;
        let area = Area {
            left: left + 1,
            right: left + width - 1,
            height: rows,
        };
        self.draw_tabs(&mut canvas, area);
        match self.page {
            Page::Mods => self.draw_mods(&mut canvas, area),
            Page::Options => self.draw_options(&mut canvas, area),
            Page::Finish => self.draw_finish(&mut canvas, area),
        }
        if let Some(popup) = &self.popup {
            self.draw_popup(&mut canvas, popup);
        }
        canvas
    }

    /// draw_worldgen_tabs: the names of the pages over a border around all.
    fn draw_tabs(&self, canvas: &mut Canvas, area: Area) {
        let (left, right) = (area.left - 1, area.right);
        let bottom = area.height - 1;
        canvas.across(2, (left, right));
        canvas.across(bottom, (left, right));
        canvas.down(left, (2, bottom));
        canvas.down(right, (2, bottom));
        for (x, y, corner) in [
            (left, 2, "┌"),
            (right, 2, "┐"),
            (left, bottom, "└"),
            (right, bottom, "┘"),
        ] {
            canvas.print((x, y), x + 1, corner, LIGHT_GRAY);
        }
        let names = [
            (Page::Mods, "월드 모드", "World Mods"),
            (Page::Options, "월드 설정", "World Options"),
            (Page::Finish, "월드 마무리", "Finalize World"),
        ];
        let mut x = left + 2;
        for (page, ko, en) in names {
            let name = self.language.text(ko, en);
            let end = x + name.width() + 1;
            let chosen = page == self.page;
            canvas.across(0, (x, end));
            canvas.print((x, 0), right, "┌", LIGHT_GRAY);
            canvas.print((end, 0), right, "┐", LIGHT_GRAY);
            canvas.print((x, 1), right, "│", LIGHT_GRAY);
            let ink = if chosen {
                LIGHT_GREEN.hilite()
            } else {
                LIGHT_GREEN
            };
            canvas.print((x + 1, 1), right, name, ink);
            canvas.print((end, 1), right, "│", LIGHT_GRAY);
            if chosen {
                canvas.print((x, 2), right, "┘", LIGHT_GRAY);
                canvas.print((x + 1, 2), right, &" ".repeat(name.width()), LIGHT_GRAY);
                canvas.print((end, 2), right, "└", LIGHT_GRAY);
            } else {
                canvas.print((x, 2), right, "┴", LIGHT_GRAY);
                canvas.print((end, 2), right, "┴", LIGHT_GRAY);
            }
            x = end + 2;
        }
    }

    fn draw_popup(&self, canvas: &mut Canvas, popup: &Popup) {
        let (text, top, question) = match popup {
            Popup::Text { text, top } => (text, *top, false),
            Popup::Question(_, text) => (text, 0, true),
        };
        let ink = if question { LIGHT_RED } else { WHITE };
        let most = canvas.width().min(WIDTH) - 4;
        let mut lines = wrap(&vec![(self.text(text).to_owned(), ink)], most);
        if question {
            lines.push(vec![]);
            lines.push(vec![
                ("[Y]".into(), YELLOW),
                (self.language.text(" 예   ", " Yes   ").into(), WHITE),
                ("[N]".into(), YELLOW),
                (self.language.text(" 아니오", " No").into(), WHITE),
            ]);
        }
        let cols = |spans: &Spans| spans.iter().map(|(text, _)| text.width()).sum::<usize>();
        let width = lines.iter().map(cols).max().unwrap_or(0).max(20);
        let height = lines.len().min(canvas.height() - 2);
        let top = top.min(lines.len() - height);
        let x = (canvas.width() - width - 4) / 2;
        let y = (canvas.height() - height - 2) / 2;
        canvas.frame((x, y), (width + 4, height + 2));
        for (i, line) in lines.iter().skip(top).take(height).enumerate() {
            canvas.spans((x + 2, y + 1 + i), x + 2 + width, line);
        }
        // More text above or below.
        if top > 0 {
            canvas.print((x + width + 1, y), x + width + 3, "▲", CYAN);
        }
        if top + height < lines.len() {
            canvas.print((x + width + 1, y + height + 1), x + width + 3, "▼", CYAN);
        }
    }
}

/// calcStartPos of BN without its option for centred menus: the first visible
/// row that keeps the chosen one in the middle of a long list.
fn first_row(chosen: usize, room: usize, rows: usize) -> usize {
    chosen
        .saturating_sub(room / 2)
        .min(rows.saturating_sub(room))
}

/// The row before or after a chosen one. BN goes round at the ends.
fn step(at: usize, down: bool, rows: usize) -> usize {
    match (rows, down) {
        (0, _) => 0,
        (_, true) => (at + 1) % rows,
        (_, false) => at.checked_sub(1).unwrap_or(rows - 1),
    }
}

#[cfg(test)]
mod tests;
