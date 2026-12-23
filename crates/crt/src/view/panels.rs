//! A list as data and the one painter that turns it into text rows. A list
//! has no Mode, text panel or drawing branch of its own.
use std::collections::BTreeSet;

use serde::Serialize;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{
    actions::ActionItem,
    fit_name,
    marks::{Mark, Shape, Tone},
    screen::{plain, unprintable, Line, Row, Span},
    Language, View, AMBER, DIM, MINT, PALE,
};
use crate::{
    client::Command,
    controls::{
        panels::{action_letter, NO_ROW, SELECT},
        MapCursor, Mode, PanelDef, PanelMenu, Session,
    },
    mission::Mission,
};
use crt_core::Point;

/// A list gives its title, rows, actions and marks. [`current`] adds the
/// selection, the commands, the filter and the text field.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ListPanel {
    pub id: &'static str,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filter: String,
    pub rows: Vec<PanelRow>,
    pub actions: Vec<ActionItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit: Option<EditView>,
    /// Squares that the player chose or knows, such as those of a zone.
    pub marks: Vec<Mark>,
    /// Stands in place of the rows when the filter leaves none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct PanelRow {
    pub id: u64,
    pub cells: Vec<String>,
    pub detail: String,
    pub enabled: bool,
    pub selected: bool,
    /// Move the cursor here. On the chosen row it confirms like Enter.
    pub command: Command,
    /// Words that the filter finds although no row shows them, such as ids.
    #[serde(skip)]
    pub terms: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct EditView {
    pub label: String,
    pub text: String,
    /// Bytes.
    pub limit: usize,
}

impl ListPanel {
    pub fn new(id: &'static str, title: impl Into<String>) -> Self {
        Self {
            id,
            title: title.into(),
            filter: String::new(),
            rows: Vec::new(),
            actions: Vec::new(),
            edit: None,
            marks: Vec::new(),
            empty: None,
        }
    }

    /// Offer an action with one of the letters of `action_letter`. Enter
    /// sends '.', which is also what a click on the chosen row does.
    pub fn action(&mut self, key: char, label: impl Into<String>) {
        debug_assert!(action_letter(key), "{key:?} cannot name an action");
        self.actions.push(ActionItem {
            key: Some(key),
            label: label.into(),
            pick: Command::Key { key },
        });
    }
}

impl PanelRow {
    pub fn new<T: Into<String>>(id: u64, cells: impl IntoIterator<Item = T>) -> Self {
        debug_assert!(id != 0, "row 0 stands for the whole list");
        Self {
            id,
            cells: cells.into_iter().map(Into::into).collect(),
            detail: String::new(),
            enabled: true,
            selected: false,
            command: Command::Stop {},
            terms: Vec::new(),
        }
    }
}

/// The filter looks at both languages. Which rows the cursor can reach must
/// not depend on the language of the screen, because the game does not know it.
fn matches(def: &PanelDef, game: &Session, menu: &PanelMenu) -> Option<BTreeSet<u64>> {
    let wanted = menu.filter.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let found = [Language::Ko, Language::En]
        .into_iter()
        .flat_map(|language| {
            let rows = (def.content)(game, menu, language).rows;
            rows.into_iter().filter(|row| {
                let shown = row.cells.iter().chain([&row.detail]);
                let mut texts = shown.chain(&row.terms);
                texts.any(|text| text.to_lowercase().contains(&wanted))
            })
        });
    Some(found.map(|row| row.id).collect())
}

/// The rows of a list that the filter leaves. The list sees the row under
/// the cursor, or 0 when there is none, so its actions and marks fit it.
fn content(game: &Session, language: Language) -> Option<ListPanel> {
    let (menu, def) = (game.panel()?, game.open_list()?);
    // The rows below a text field help to type. The filter must not hide them.
    if menu.edit.as_ref().is_some_and(|edit| !edit.is_filter()) {
        return Some((def.content)(game, menu, language));
    }
    let found = matches(def, game, menu);
    let filtered = |menu: &PanelMenu| {
        let mut list = (def.content)(game, menu, language);
        if let Some(found) = &found {
            list.rows.retain(|row| found.contains(&row.id));
        }
        list
    };
    let mut list = filtered(menu);
    let kept = menu
        .row
        .filter(|&id| id == NO_ROW || list.rows.iter().any(|row| row.id == id));
    let row = kept.or(list.rows.first().map(|row| row.id)).unwrap_or(0);
    if menu.row != Some(row) {
        let menu = PanelMenu {
            row: Some(row),
            ..menu.clone()
        };
        list = filtered(&menu);
    }
    // Enter confirms the chosen row. Without one it would do nothing.
    if row == NO_ROW && !list.rows.is_empty() {
        list.actions.retain(|item| item.key != Some('.'));
    }
    Some(list)
}

/// The ids of the shown rows from top to bottom.
pub(crate) fn visible(game: &Session) -> Vec<u64> {
    content(game, Language::default())
        .map(|list| list.rows.iter().map(|row| row.id).collect())
        .unwrap_or_default()
}

/// The chosen row, or the first one when that is gone. None after an action
/// that took its own row away.
pub(crate) fn selected(game: &Session) -> Option<u64> {
    let ids = visible(game);
    let row = game.panel()?.row;
    if row == Some(NO_ROW) {
        return None;
    }
    row.filter(|id| ids.contains(id)).or(ids.first().copied())
}

/// The open list with everything that a client shows and sends back.
pub(crate) fn current(game: &Session, language: Language) -> Option<ListPanel> {
    let menu = game.panel()?;
    let mut list = content(game, language)?;
    let selected = selected(game);
    let id = list.id;
    let choose = |row, action| Command::Choose {
        panel: id.into(),
        row,
        action,
    };
    // Enter confirms a row. Without one it would do nothing.
    if list.rows.is_empty() {
        list.actions.retain(|item| item.key != Some('.'));
    }
    let confirms = list.actions.iter().any(|item| item.key == Some('.'));
    clean(&mut list.title);
    for row in &mut list.rows {
        row.cells.iter_mut().for_each(clean);
        clean(&mut row.detail);
        row.selected = Some(row.id) == selected;
        let confirm = row.selected && row.enabled && confirms;
        row.command = choose(row.id, if confirm { '.' } else { SELECT });
    }
    for item in &mut list.actions {
        clean(&mut item.label);
        if let Some(key) = item.key {
            item.pick = choose(selected.unwrap_or(0), key);
        }
    }
    list.filter.clone_from(&menu.filter);
    if list.rows.is_empty() && !list.filter.is_empty() {
        let text = language.text("찾은 항목이 없습니다.", "Nothing found.");
        list.empty = Some(text.into());
    }
    list.edit = menu.edit.as_ref().map(|edit| EditView {
        label: language.text(&edit.label[0], &edit.label[1]).to_owned(),
        text: edit.text.clone(),
        limit: edit.limit,
    });
    Some(list)
}

/// A name from a mod can contain anything.
fn clean(text: &mut String) {
    text.retain(|ch| !unprintable(ch));
}

/// The marks of the open list and its cursor, in drawing order.
pub(crate) fn signs(game: &Session) -> Vec<Mark> {
    let list = content(game, Language::default());
    let mut marks = list.map(|list| list.marks).unwrap_or_default();
    if let Some(cursor) = game.map_cursor() {
        marks.extend(cursor_marks(cursor));
    }
    marks
}

/// The outline of the area and the cursor itself, which comes last. They say
/// nothing about the squares, so they may lie where nothing is in sight.
fn cursor_marks(cursor: MapCursor) -> Vec<Mark> {
    let MapCursor { at, anchor, .. } = cursor;
    let mark = |at, shape| Mark {
        at,
        shape,
        tone: Tone::Warn,
        glyph: None,
    };
    let from = anchor.unwrap_or(at);
    let (left, right) = (from.x.min(at.x), from.x.max(at.x));
    let (top, bottom) = (from.y.min(at.y), from.y.max(at.y));
    let edge = move |x: u16, y: u16| x == left || x == right || y == top || y == bottom;
    (top..=bottom)
        .flat_map(|y| (left..=right).map(move |x| (x, y)))
        .filter(|&(x, y)| edge(x, y))
        .map(|(x, y)| Point { x, y })
        .filter(|&square| square != at)
        .map(|square| mark(square, Shape::Fill))
        .chain([mark(at, Shape::Frame)])
        .collect()
}

/// Break a text into lines of at most `width` columns, at spaces if possible.
pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for ch in text.chars() {
        let line = lines.last_mut().expect("at least one line");
        line.push(ch);
        // A sign can make the one before it wider, so measure the whole line.
        if line.width() <= width {
            continue;
        }
        let last = line.len() - ch.len_utf8();
        let next = match line[..last].rfind(' ') {
            _ if ch == ' ' => {
                line.pop();
                String::new()
            }
            Some(space) => {
                let next = line.split_off(space + 1);
                line.pop();
                next
            }
            // Keep a sign without a width together with its letter.
            None => {
                let mut signs = line.char_indices().rev();
                let letter = signs.find(|(_, ch)| ch.width().unwrap_or(0) > 0);
                line.split_off(letter.map_or(last, |(at, _)| at))
            }
        };
        lines.push(next);
    }
    lines
}

/// One width per column. The widest column gives way when they do not fit.
fn columns(rows: &[PanelRow], width: usize) -> Vec<usize> {
    let count = rows.iter().map(|row| row.cells.len()).max().unwrap_or(0);
    let mut sizes: Vec<_> = (0..count)
        .map(|i| {
            let cells = rows.iter().filter_map(|row| row.cells.get(i));
            cells.map(|cell| cell.width()).max().unwrap_or(0)
        })
        .collect();
    let room = width.saturating_sub(2 * count.saturating_sub(1));
    while sizes.iter().sum::<usize>() > room {
        let widest = sizes.iter_mut().max().expect("a column");
        *widest -= 1;
    }
    sizes
}

fn line(text: impl Into<String>, fg: Option<u8>) -> Line {
    vec![Span {
        text: text.into(),
        fg,
        bg: None,
    }]
}

fn heading(list: &ListPanel, width: usize) -> Line {
    let place = list.rows.iter().position(|row| row.selected);
    let place = place.map_or(0, |index| index + 1);
    let mut end = format!("   {place}/{}", list.rows.len());
    if !list.filter.is_empty() {
        end.push_str(&format!("   / {}", fit_name(&list.filter, width / 3)));
    }
    let title = fit_name(&list.title, width.saturating_sub(end.width()));
    vec![
        Span {
            text: format!(" {title}"),
            fg: Some(AMBER),
            bg: None,
        },
        Span {
            text: end,
            fg: None,
            bg: None,
        },
    ]
}

/// The text rows of a list: title, rows around the chosen one, its detail,
/// and then the text field or the actions. The first two columns of a row
/// say which one is chosen, so it can be seen without colour.
pub(crate) fn rows(list: &ListPanel, cols: u16, rows: u16) -> Vec<Row> {
    let width = usize::from(cols).saturating_sub(2);
    let text_row = |line| Row {
        line,
        selected: false,
        pick: None,
    };
    let indent = |text: String| format!(" {text}");
    let chosen = list.rows.iter().position(|row| row.selected);
    let sizes = columns(&list.rows, width.saturating_sub(4));
    let mut detail = chosen.map_or(Vec::new(), |i| wrap(&list.rows[i].detail, width));
    // A break between parts of a detail leaves some of the spaces behind.
    detail
        .iter_mut()
        .for_each(|line| *line = line.trim().into());
    detail.retain(|line| !line.is_empty());
    // A chosen row that is cut is written out again, so that similar names
    // can be told apart, unless the lines of its detail show all that is cut.
    let full = chosen.filter(|&i| {
        let row = &list.rows[i];
        let shown = detail.len() <= 3;
        let mut both = row.cells.iter().zip(&sizes);
        both.any(|(cell, &size)| cell.width() > size && !(shown && row.detail.contains(cell)))
    });
    let full = full.map_or(Vec::new(), |i| {
        let cells = list.rows[i].cells.iter().filter(|cell| !cell.is_empty());
        wrap(
            &cells.map(String::as_str).collect::<Vec<_>>().join(" · "),
            width,
        )
    });
    detail.truncate(3);
    let below: Vec<_> = if let Some(edit) = &list.edit {
        // The end of a long text is where the player types.
        let text = wrap(&format!("{}_", edit.text), width);
        let used = format!("{}/{}", edit.text.len(), edit.limit);
        let label = fit_name(&edit.label, width.saturating_sub(used.width() + 3));
        std::iter::once(format!("{label}   {used}"))
            .chain(text.iter().skip(text.len().saturating_sub(3)).cloned())
            .map(|text| line(indent(text), Some(MINT)))
            .collect()
    } else {
        // A refused row cannot be confirmed. Its detail says why.
        let refused = chosen.is_some_and(|i| !list.rows[i].enabled);
        let offered = list.actions.iter();
        let offered = offered.filter(|item| !(refused && item.key == Some('.')));
        let hints = offered.map(|item| match item.key {
            Some('.') => format!("Enter {}", item.label),
            Some(key) => format!("{} {}", key.to_ascii_uppercase(), item.label),
            None => item.label.clone(),
        });
        // Never break an action in the middle. F1 lists all of them.
        let mut lines = vec![String::new()];
        for hint in hints {
            let line = lines.last_mut().expect("at least one line");
            if line.is_empty() {
                *line = fit_name(&hint, width);
            } else if line.width() + 3 + hint.width() <= width {
                line.push_str("   ");
                line.push_str(&hint);
            } else {
                lines.push(fit_name(&hint, width));
            }
        }
        lines.truncate(2);
        lines
            .into_iter()
            .map(|text| line(indent(text), Some(PALE)))
            .collect()
    };
    let room = usize::from(rows)
        .saturating_sub(1 + full.len() + detail.len() + below.len())
        .max(1);
    let start = chosen
        .unwrap_or(0)
        .saturating_sub(room / 2)
        .min(list.rows.len().saturating_sub(room));
    let entry = |row: &PanelRow| {
        let mut text = String::from(if row.selected { "  > " } else { "    " });
        for (cell, &size) in row.cells.iter().zip(&sizes) {
            let cell = fit_name(cell, size);
            let gap = size - cell.width() + 2;
            text.push_str(&cell);
            text.extend(std::iter::repeat(' ').take(gap));
        }
        text.truncate(text.trim_end().len());
        let color = match (row.enabled, row.selected) {
            (false, _) => Some(DIM),
            (true, true) => Some(PALE),
            (true, false) => None,
        };
        Row {
            line: line(text, color),
            selected: row.selected,
            // While a text is open, a click must not throw it away.
            pick: list.edit.is_none().then(|| row.command.clone()),
        }
    };
    let entries = list.rows.iter().skip(start).take(room).map(entry);
    let empty = list.empty.iter();
    let empty = empty.map(|text| text_row(line(format!("    {text}"), Some(DIM))));
    std::iter::once(text_row(heading(list, width)))
        .chain(empty)
        .chain(entries)
        .chain(
            full.into_iter()
                .map(|d| text_row(line(indent(d), Some(PALE)))),
        )
        .chain(
            detail
                .into_iter()
                .map(|d| text_row(line(indent(d), Some(DIM)))),
        )
        .chain(below.into_iter().map(text_row))
        .collect()
}

impl View {
    /// The text of a line with its colours, for the older text screens.
    pub(super) fn painted(&self, line: &Line) -> String {
        if self.color {
            line.iter().map(Span::escaped).collect()
        } else {
            plain(line)
        }
    }

    /// The rows of the open list. None while the player uses the map.
    pub(super) fn list_rows(&self, game: &Session, cols: u16, height: u16) -> Option<Vec<Row>> {
        if game.mode != Mode::Panel || game.map_cursor().is_some() {
            return None;
        }
        let Some(list) = current(game, self.language) else {
            let text = self.language.text(
                " 이 목록은 지금 볼 수 없습니다.",
                " This list is not available.",
            );
            return Some(vec![Row {
                line: line(text, None),
                selected: false,
                pick: None,
            }]);
        };
        let news = self.report_rest(game, cols).into_iter().map(|text| Row {
            line: line(format!(" {text}"), None),
            selected: false,
            pick: None,
        });
        let mut shown: Vec<_> = news.collect();
        // Three lines above and one line of keys below belong to the screen.
        let room = height.saturating_sub(4 + shown.len() as u16);
        shown.extend(rows(&list, cols, room));
        Some(shown)
    }

    pub(super) fn list_keys(&self, game: &Session) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        if game.text_field().is_some() {
            tr(
                " Enter 완료   Backspace 한 글자 삭제   Esc 취소",
                " Enter done   Backspace erase   Esc cancel",
            )
        } else {
            tr(
                " ↑↓ PgUp/Dn  / 검색   F1 행동   P 저장   Esc 닫기",
                " ↑↓ PgUp/Dn  / filter  F1 menu  P save  Esc close",
            )
        }
        .into()
    }

    /// What the survivor sees or remembers at the cursor.
    pub(super) fn cursor_hint(&self, mission: &Mission, at: Point, cols: u16) -> String {
        let text = format!(" ({},{})  {}", at.x, at.y, self.inspect(mission, at));
        fit_name(&text, usize::from(cols.saturating_sub(1)))
    }

    pub(super) fn cursor_task(&self, game: &Session, cursor: MapCursor, cols: u16) -> String {
        let task = match (cursor.area, cursor.anchor) {
            (false, _) => self.language.text("칸을 고르세요.", "Choose a square."),
            (true, None) => self
                .language
                .text("첫 모서리를 고르세요.", "Choose the first corner."),
            (true, Some(_)) => self
                .language
                .text("반대쪽 모서리를 고르세요.", "Choose the opposite corner."),
        };
        let title = current(game, self.language).map_or(String::new(), |list| list.title);
        let room = usize::from(cols).saturating_sub(task.width() + 5);
        format!("{}   {task}", fit_name(&title, room))
    }

    pub(super) fn cursor_keys(&self) -> [String; 2] {
        let tr = |ko, en| self.language.text(ko, en).to_owned();
        [
            tr(
                " 방향키 커서 이동   Enter 선택   Esc 취소",
                " Arrows move   Enter choose   Esc cancel",
            ),
            tr(
                " 고르는 동안 시간은 멈춥니다.   P 저장   Q 종료",
                " Time is paused while you choose.   P save   Q quit",
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two names that differ only at the end look the same once they are cut.
    /// The chosen row is then written out under the list. A row that fits is
    /// not repeated.
    #[test]
    fn a_cut_row_is_written_out_in_full() {
        let text = |name: &str| {
            let mut list = ListPanel::new("sample", "Sample");
            let mut row = PanelRow::new(1, ["A creature with a long name", name]);
            row.selected = true;
            list.rows.push(row);
            let shown = rows(&list, 56, 17);
            shown
                .iter()
                .map(|row| plain(&row.line))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let long = "Attach leash: #4 short rope of hemp";
        let cut = text(long);
        assert!(cut.contains('…'), "{cut}");
        let joined = cut.replace("\n ", " ");
        assert!(joined.contains(long), "{cut}");
        assert_eq!(text("Play").matches("Play").count(), 1);
    }
}
