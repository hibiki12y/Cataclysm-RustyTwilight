//! show_worldgen_tab_modselection: the installed mods on the left, the load
//! order on the right and the chosen mod below.

use crossterm::event::KeyCode;
use crt_core::{
    mods::ModIndex,
    setup::{add_mod, move_mod, remove_mod, Bilingual, ModEntry, ModTab, Move},
};
use unicode_width::UnicodeWidthStr;

use super::{first_row, step, Area, Pages};
use crate::{
    view::Language,
    worldgen::{
        canvas::{
            wrap, Canvas, Spans, CYAN, DARK_GRAY, LIGHT_BLUE, LIGHT_GRAY, LIGHT_GREEN, LIGHT_RED,
            MAGENTA, RED, WHITE, YELLOW,
        },
        line::Line,
    },
};

const TABS: [(ModTab, &str, &str); 3] = [
    (ModTab::Default, "기본", "Default"),
    (ModTab::Blacklist, "금지", "Blacklist"),
    (ModTab::Balance, "난이도", "Balance"),
];

/// One of the two lists of the page.
struct List<'e> {
    mods: Vec<&'e ModEntry>,
    chosen: usize,
    /// Whether the keys belong to it.
    marked: bool,
}

/// mod_ui::get_information.
fn information(entry: &ModEntry, index: &ModIndex, language: Language) -> Spans {
    let mut info = Spans::new();
    let mut field = |ko: &str, en: &str, value: String, ink| {
        info.push((language.text(ko, en).to_owned(), LIGHT_BLUE));
        info.push((": ".into(), WHITE));
        info.push((value + "\n", ink));
    };
    if entry.obsolete {
        field(
            "주의",
            "Warning",
            language
                .text(
                    "이 모드는 구식이며, 심각한 오류를 포함할 수 있습니다.",
                    "This mod is marked as obsolete and may contain severe errors.",
                )
                .into(),
            YELLOW,
        );
    }
    if !entry.license.is_empty() {
        // Nobody may change these mods.
        let closed = ["All Rights Reserved", "Source Available"].contains(&&*entry.license);
        let ink = if closed { LIGHT_RED } else { LIGHT_GREEN };
        field("라이센스", "License", entry.license.clone(), ink);
    }
    let named = |ids: &[String]| {
        let name = |id: &String| {
            let entries = index.entries();
            let name = entries.get(id).map_or(id.as_str(), |info| &info.name);
            format!("[{name}]")
        };
        ids.iter().map(name).collect::<Vec<_>>().join(", ")
    };
    for (ko, en, value) in [
        ("원작자", "Authors", entry.authors.join(", ")),
        ("관리자", "Maintainers", entry.maintainers.join(", ")),
        ("선행모드", "Dependencies", named(&entry.dependencies)),
        ("충돌", "Conflicts", named(&entry.conflicts)),
        ("모드 버전", "Mod version", entry.version.clone()),
    ] {
        if !value.is_empty() {
            field(ko, en, value, WHITE);
        }
    }
    if entry.scripts {
        // BN names the version of its interface here.
        let how = language.text(
            "--lua-mods로 허용한 모드의 코드만 실행합니다",
            "only runs for a mod that --lua-mods allows",
        );
        field("Lua 필요", "Needs Lua", how.into(), WHITE);
    }
    let description = &entry.description;
    let description = language.text(&description.ko, &description.en);
    info.push((description.to_owned(), WHITE));
    info
}

impl Pages<'_> {
    /// Add the mods again one by one, as BN does whenever it shows the page.
    /// What no longer fits drops out.
    pub(super) fn fill(&mut self, wanted: &[String]) {
        let mut mods = vec![];
        for id in wanted {
            if let Ok(more) = add_mod(self.index, &mods, id) {
                mods = more;
            }
        }
        self.setup.mods = mods;
        self.ordered = 0;
    }

    fn entry(&self, id: &str) -> Option<&ModEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// The mods of the open tab: without those in the load order, and without
    /// obsolete ones until the player asks for them.
    fn shelf(&self) -> Vec<&ModEntry> {
        let filter = self.filter.to_lowercase();
        let shown = |entry: &&ModEntry| {
            entry.tab == self.tab
                && (self.obsolete || !entry.obsolete)
                && !self.setup.mods.contains(&entry.id)
                && self.text(&entry.name).to_lowercase().contains(&filter)
        };
        self.entries.iter().filter(shown).collect()
    }

    fn active(&self) -> Vec<&ModEntry> {
        let mods = self.setup.mods.iter();
        mods.filter_map(|id| self.entry(id)).collect()
    }

    fn chosen_mod(&self) -> Option<&ModEntry> {
        if self.ordering {
            self.active().get(self.ordered).copied()
        } else {
            self.shelf().get(self.listed).copied()
        }
    }

    /// Keep the marks on their mods after another filter.
    fn refilter(&mut self, change: impl FnOnce(&mut Self)) {
        let shelf = self.shelf();
        let before = shelf.get(self.listed).map(|entry| entry.id.clone());
        change(self);
        let same = |entry: &&ModEntry| Some(&entry.id) == before.as_ref();
        self.listed = self.shelf().iter().position(same).unwrap_or(0);
    }

    pub(super) fn press_mods(&mut self, key: KeyCode) {
        if let Some((mut line, before)) = self.filtering.take() {
            match key {
                KeyCode::Enter => {}
                KeyCode::Esc => self.refilter(|page| page.filter = before),
                _ => {
                    line.press(key);
                    let filter = line.text();
                    self.refilter(|page| page.filter = filter);
                    self.filtering = Some((line, before));
                }
            }
            return;
        }
        match key {
            KeyCode::Up | KeyCode::Char('k' | '8') => self.mark(false),
            KeyCode::Down | KeyCode::Char('j' | '2') => self.mark(true),
            KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | '4' | 'l' | '6') => {
                self.ordering = !self.ordering;
            }
            KeyCode::Enter => self.switch_mod(),
            KeyCode::Char('+') => self.shift(Move::Up),
            KeyCode::Char('-') => self.shift(Move::Down),
            KeyCode::Char(ch @ ('<' | '>')) if !self.ordering => {
                let at = TABS.iter().position(|(tab, ..)| *tab == self.tab);
                self.tab = TABS[step(at.unwrap_or(0), ch == '>', TABS.len())].0;
                self.listed = 0;
            }
            KeyCode::Char('o') => self.refilter(|page| page.obsolete = !page.obsolete),
            KeyCode::Char('f' | 'F' | '/') => {
                let line = Line::new(&self.filter, 256);
                self.filtering = Some((line, self.filter.clone()));
            }
            KeyCode::Char('v') => {
                let Some(entry) = self.chosen_mod() else {
                    return;
                };
                let text = |language| {
                    let info = information(entry, self.index, language);
                    info.into_iter().map(|(text, _)| text).collect::<String>()
                };
                let text = Bilingual::new(text(Language::Ko), text(Language::En));
                self.say(text);
            }
            KeyCode::Char('?') => self.say(Bilingual::new(
                "위/아래  모드 고르기\n\
                 왼쪽/오른쪽  모드 목록과 불러오기 순서 바꾸기\n\
                 Enter  모드 활성화 / 비활성화\n\
                 + / -  선택한 모드를 위 / 아래로 이동\n\
                 < / >  모드 목록 탭 바꾸기\n\
                 /  필터\n\
                 o  구식 모드 보기\n\
                 v  전체 설명 보기\n\
                 Tab  다음 탭\n\
                 F2  언어\n\
                 Esc  종료",
                "Up/Down  choose a mod\n\
                 Left/Right  switch to the other list\n\
                 Enter  activate / deactivate the mod\n\
                 + / -  move the chosen mod up / down\n\
                 < / >  switch the Mod List tab\n\
                 /  filter\n\
                 o  show obsolete mods\n\
                 v  view the full description\n\
                 Tab  next tab\n\
                 F2  language\n\
                 Esc  quit",
            )),
            KeyCode::Tab => self.open_options(),
            KeyCode::BackTab | KeyCode::Esc | KeyCode::Char('q' | 'Q' | ' ') => self.ask_abort(),
            _ => {}
        }
    }

    fn mark(&mut self, down: bool) {
        if self.ordering {
            self.ordered = step(self.ordered, down, self.setup.mods.len());
        } else {
            self.listed = step(self.listed, down, self.shelf().len());
        }
    }

    /// Take the chosen mod into the world or out of it.
    fn switch_mod(&mut self) {
        let Some(entry) = self.chosen_mod().cloned() else {
            return;
        };
        let change = if self.ordering { remove_mod } else { add_mod };
        match change(self.index, &self.setup.mods, &entry.id) {
            Ok(mods) => self.setup.mods = mods,
            Err(why) => {
                let title = |name: &str| format!("{name} [{}]", entry.id);
                let (ko, en) = (title(&entry.name.ko), title(&entry.name.en));
                self.say(Bilingual::new(
                    format!("모드 {ko}을(를) 추가할 수 없습니다.\n\n{}", why.ko),
                    format!("Cannot add mod {en}.\n\n{}", why.en),
                ));
            }
        }
        let last = self.setup.mods.len().saturating_sub(1);
        self.ordered = self.ordered.min(last);
        if self.ordering {
            self.listed = 0;
            self.ordering = !self.setup.mods.is_empty();
        }
        self.listed = self.listed.min(self.shelf().len().saturating_sub(1));
    }

    /// Move the chosen mod in the load order. BN does nothing if it cannot.
    fn shift(&mut self, to: Move) {
        let Some(id) = self.setup.mods.get(self.ordered).filter(|_| self.ordering) else {
            return;
        };
        if let Ok(mods) = move_mod(self.index, &self.setup.mods, id, to) {
            self.setup.mods = mods;
            self.ordered = step(self.ordered, to == Move::Down, self.setup.mods.len());
        }
    }

    pub(super) fn draw_mods(&self, canvas: &mut Canvas, area: Area) {
        let Area {
            left,
            right,
            height,
        } = area;
        let half = left + (right - left) / 2;
        // The lists end here, the hints and the description follow.
        let below = height - 8;
        self.draw_mod_borders(canvas, area, half);
        let lists = [
            (false, (left, half - 3), "모드 목록", "Mod List"),
            (
                true,
                (half + 3, right),
                "모드 불러오기 순서",
                "Mod Load Order",
            ),
        ];
        for (ordering, (start, end), ko, en) in lists {
            let name = self.language.text(ko, en);
            canvas.center(3, (start, end), name, CYAN);
            let marked = ordering == self.ordering;
            if marked {
                let side = (end - start).saturating_sub(name.width()) / 2;
                let x = start + side;
                canvas.print((x.saturating_sub(3), 3), end, "<", RED);
                canvas.print((x + name.width() + 2, 3), end, ">", RED);
            }
            let (mods, chosen) = if ordering {
                (self.active(), self.ordered)
            } else {
                (self.shelf(), self.listed)
            };
            if mods.is_empty() {
                let (ko, en) = if ordering {
                    ("--활성화된 모드 없음--", "--NO ACTIVE MODS--")
                } else if self.filter.is_empty() {
                    ("--사용 가능한 모드 없음--", "--NO AVAILABLE MODS--")
                } else {
                    ("--결과 없음--", "--NO MATCHES--")
                };
                let text = self.language.text(ko, en);
                canvas.center(5, (start, end), text, RED);
                continue;
            }
            let list = List {
                mods,
                chosen,
                marked,
            };
            self.draw_list(canvas, &list, (start, end), below);
        }

        self.draw_filter(canvas, area, half);
        let Some(entry) = self.chosen_mod() else {
            return;
        };
        let info = information(entry, self.index, self.language);
        let lines = wrap(&info, right - left - 2);
        for (i, line) in lines.iter().take(4).enumerate() {
            canvas.spans((left + 1, height - 5 + i), right, line);
        }
        if lines.len() > 4 {
            let more = self
                .language
                .text("…v = 전체 설명 보기", "…v = View full description");
            let x = right - more.width();
            canvas.print((x, height - 2), right, more, LIGHT_GREEN);
        }
    }

    /// draw_modselection_borders.
    fn draw_mod_borders(&self, canvas: &mut Canvas, area: Area, half: usize) {
        let Area {
            left,
            right,
            height,
        } = area;
        let below = height - 8;
        canvas.across(4, (left, right));
        canvas.across(below, (left, right));
        for x in [half - 3, half + 2] {
            canvas.down(x, (3, below));
            canvas.print((x, 2), x + 1, "┬", LIGHT_GRAY);
            canvas.print((x, below), x + 1, "┴", LIGHT_GRAY);
        }
        canvas.print((half - 3, 4), right, "┤    ├", LIGHT_GRAY);
        for y in [4, below] {
            canvas.print((left - 1, y), left, "├", LIGHT_GRAY);
            canvas.print((right, y), right + 1, "┤", LIGHT_GRAY);
        }
        let key = |keys: &str| (format!("[{keys}]"), YELLOW);
        let gray = |ko: &str, en: &str| (self.language.text(ko, en).to_owned(), LIGHT_GRAY);
        let hint_width = right - left - 2;
        let hints = vec![
            key("Shift+Tab/Tab"),
            gray(" = 메인탭 바꾸기  ", " = switch Main-Tab  "),
            key("←/→"),
            gray(" = 목록 바꾸기  ", " = switch lists  "),
            key("</>"),
            gray(" = 모드 목록 탭 바꾸기  ", " = switch Mod List Tab  "),
            key("Enter"),
            gray(" = 활성화 / 비활성화  ", " = activate / deactivate  "),
            key("?"),
            gray(" = 단축키", " = keybindings"),
        ];
        let mut lines = wrap(&hints, hint_width);
        if lines.len() > 2 {
            // Keep all five hints intact in two rows at narrow widths such as 56x21.
            let compact = vec![
                key("Shift+Tab/Tab"),
                gray(" = 메인탭  ", " = main tab  "),
                key("←/→"),
                gray(" = 목록\n", " = lists\n"),
                key("</>"),
                gray(" = 모드탭  ", " = mod tab  "),
                key("Enter"),
                gray(" = 활성/비활성  ", " = toggle  "),
                key("?"),
                gray(" = 단축키", " = keybindings"),
            ];
            lines = wrap(&compact, hint_width);
        }
        for (i, line) in lines.iter().take(2).enumerate() {
            canvas.spans((left + 1, below + 1 + i), right, line);
        }
        let mut x = left + 1;
        for (tab, ko, en) in TABS {
            let ink = if tab == self.tab {
                LIGHT_GREEN.hilite()
            } else {
                LIGHT_GREEN
            };
            x = canvas.print((x, 4), half - 3, "[", WHITE);
            x = canvas.print((x, 4), half - 3, self.language.text(ko, en), ink);
            x = canvas.print((x, 4), half - 3, "]", WHITE) + 1;
        }
    }

    fn draw_filter(&self, canvas: &mut Canvas, area: Area, half: usize) {
        let y = area.height - 8;
        let end = half - 3;
        let ink = if self.filtering.is_some() {
            CYAN
        } else {
            LIGHT_GRAY
        };
        let x = canvas.print((area.left + 1, y), end, "< ", ink);
        if let Some((line, _)) = &self.filtering {
            canvas.print((x, y), end - 2, &" ".repeat(end - 2 - x), WHITE);
            line.draw(canvas, (x, y), end - 2);
            canvas.print((end - 2, y), end, " >", ink);
            return;
        }
        let x = canvas.print(
            (x, y),
            end,
            self.language.text("[/] 필터", "[/] Filter"),
            ink,
        );
        let x = if self.filter.is_empty() {
            x
        } else {
            let x = canvas.print((x, y), end - 2, ": ", ink);
            canvas.trim((x, y), end - 2, &self.filter, WHITE)
        };
        canvas.print((x, y), end, " >", ink);
    }

    /// draw_mod_list: the mods under the names of their categories.
    fn draw_list(
        &self,
        canvas: &mut Canvas,
        list: &List,
        (start, end): (usize, usize),
        below: usize,
    ) {
        let mut rows = vec![];
        let mut category = None;
        let mut at = 0;
        for (i, entry) in list.mods.iter().enumerate() {
            if category != Some(&entry.category_name) {
                category = Some(&entry.category_name);
                rows.push((self.text(&entry.category_name).to_owned(), MAGENTA, false));
            }
            if i == list.chosen {
                at = rows.len();
            }
            let name = format!("{} [{}]", self.text(&entry.name), entry.id);
            rows.push(if entry.obsolete {
                (name + "*", DARK_GRAY, true)
            } else {
                (name, WHITE, true)
            });
        }
        let room = below - 5;
        let mut first = first_row(at, room, rows.len());
        // The first mod shows its category too.
        if list.chosen == 0 {
            first = 0;
        }
        for (i, (name, ink, is_mod)) in rows.iter().enumerate().skip(first).take(room) {
            let y = 5 + i - first;
            let x = start + if *is_mod { 4 } else { 1 };
            if i == at {
                let ink = if list.marked { YELLOW } else { LIGHT_BLUE };
                canvas.print((start + 1, y), end, ">> ", ink);
            }
            canvas.trim((x, y), end, name, *ink);
        }
    }
}
