//! The options of BN's page "world_default", options_manager::show.

use crossterm::event::KeyCode;
use crt_core::{
    setup::{Bilingual, OptionKind, WorldOption},
    OptionValue,
};

use super::{first_row, step, Area, Page, Pages};
use crate::worldgen::{
    canvas::{wrap, Canvas, LIGHT_GRAY, LIGHT_GREEN, LIGHT_RED, WHITE, YELLOW},
    line::Line,
};

/// A line of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Blank,
    /// The title of a part, by the first option in it.
    Group(usize),
    Option(usize),
}

/// The value after one press of an arrow. BN goes round at the ends.
fn next(option: &WorldOption, value: &OptionValue, up: bool) -> OptionValue {
    match (option.kind, value) {
        (OptionKind::Int { min, max, .. }, OptionValue::Int(n)) => {
            let n = if up { n + 1 } else { n - 1 };
            OptionValue::Int(if n > max {
                min
            } else if n < min {
                max
            } else {
                n
            })
        }
        (OptionKind::Float { min, max, step }, OptionValue::Float(n)) => {
            let n = if up { n + step } else { n - step };
            // Without the dust of the sum, so that the default comes back.
            let n = (n * 1e6).round() / 1e6;
            OptionValue::Float(if n > max {
                min
            } else if n < min {
                max
            } else {
                n
            })
        }
        (OptionKind::Choice, OptionValue::Text(id)) => {
            let choices = &option.choices;
            let at = choices.iter().position(|choice| choice.id == id);
            let next = step(at.unwrap_or(0), up, choices.len());
            OptionValue::Text(choices[next].id.to_owned())
        }
        (_, OptionValue::Bool(on)) => OptionValue::Bool(!on),
        (_, value) => value.clone(),
    }
}

impl Pages<'_> {
    /// The visible lines. The options of a closed part are not among them.
    pub(super) fn rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        let mut before: Option<&WorldOption> = None;
        for (i, option) in self.options.iter().enumerate() {
            let group = |option: &WorldOption| option.group.as_ref().map(|group| group.id);
            if before.is_some_and(|before| before.section != option.section) {
                rows.push(Row::Blank);
            }
            if let Some(id) = group(option) {
                if before.and_then(group) != Some(id) {
                    rows.push(Row::Group(i));
                }
            }
            if group(option).map_or(true, |id| self.open.contains(id)) {
                rows.push(Row::Option(i));
            }
            before = Some(option);
        }
        rows
    }

    /// The value in the new world: of the mod that fixes it, of the player or
    /// of BN.
    fn value<'o>(&'o self, option: &'o WorldOption) -> &'o OptionValue {
        let fixed = option.fixed.as_ref().map(|fix| &fix.value);
        let chosen = || self.setup.options.get(option.id);
        fixed.or_else(chosen).unwrap_or(&option.default)
    }

    fn value_name(&self, option: &WorldOption, value: &OptionValue) -> String {
        match (option.kind, value) {
            (_, OptionValue::Bool(true)) => self.language.text("켬", "True").into(),
            (_, OptionValue::Bool(false)) => self.language.text("끔", "False").into(),
            (OptionKind::Int { percent: true, .. }, value) => format!("{value}%"),
            (_, OptionValue::Float(n)) => format!("{n:.2}"),
            (_, OptionValue::Text(id)) => {
                let named = option.choices.iter().find(|choice| choice.id == id);
                named
                    .map_or(id.as_str(), |choice| self.text(&choice.name))
                    .to_owned()
            }
            (_, value) => value.to_string(),
        }
    }

    /// The option that must be on for this one to count, if it is off.
    fn lacks(&self, option: &WorldOption) -> Option<&WorldOption> {
        let needed = self
            .options
            .iter()
            .find(|o| Some(o.id) == option.requires)?;
        (*self.value(needed) != OptionValue::Bool(true)).then_some(needed)
    }

    pub(super) fn press_options(&mut self, key: KeyCode) {
        let rows = self.rows();
        let Some(&row) = rows.get(self.option) else {
            return;
        };
        if let (Some(mut line), Row::Option(i)) = (self.number.take(), row) {
            match key {
                KeyCode::Esc => {}
                KeyCode::Enter => self.typed(i, line.text().trim()),
                _ => {
                    let digit =
                        |ch: char| ch.is_ascii_digit() || matches!(ch, '.' | '-' | '%' | ',');
                    if !matches!(key, KeyCode::Char(ch) if !digit(ch)) {
                        line.press(key);
                    }
                    self.number = Some(line);
                }
            }
            return;
        }
        match key {
            KeyCode::Up | KeyCode::Char('k' | '8') => self.mark_row(&rows, false),
            KeyCode::Down | KeyCode::Char('j' | '2') => self.mark_row(&rows, true),
            KeyCode::Left
            | KeyCode::Right
            | KeyCode::Enter
            | KeyCode::Char('h' | '4' | 'l' | '6') => match row {
                Row::Group(i) => {
                    let id = self.options[i].group.as_ref().map(|group| group.id);
                    if let Some(id) = id.filter(|id| !self.open.remove(id)) {
                        self.open.insert(id);
                    }
                }
                Row::Option(i) => self.change(i, key),
                Row::Blank => {}
            },
            KeyCode::Char('?') => self.say(Bilingual::new(
                "위/아래  설정 고르기\n\
                 왼쪽/오른쪽  값 바꾸기, 묶음 펴기와 접기\n\
                 Enter  수 입력하기\n\
                 Tab  다음 탭\n\
                 Shift+Tab  이전 탭\n\
                 F2  언어\n\
                 Esc  종료",
                "Up/Down  choose an option\n\
                 Left/Right  change the value, open or close a part\n\
                 Enter  type a number\n\
                 Tab  next tab\n\
                 Shift+Tab  previous tab\n\
                 F2  language\n\
                 Esc  quit",
            )),
            KeyCode::Tab => self.page = Page::Finish,
            KeyCode::BackTab => self.page = Page::Mods,
            KeyCode::Esc | KeyCode::Char('q' | 'Q' | ' ') => self.ask_abort(),
            _ => {}
        }
    }

    fn mark_row(&mut self, rows: &[Row], down: bool) {
        loop {
            self.option = step(self.option, down, rows.len());
            if rows[self.option] != Row::Blank {
                return;
            }
        }
    }

    fn change(&mut self, i: usize, key: KeyCode) {
        let option = &self.options[i];
        if option.fixed.is_some() {
            return self.say(Bilingual::new(
                "이 세계에 적용된 모드에 의한 설정입니다.",
                "Set by a mod in this world.",
            ));
        }
        if let Some(needed) = self.lacks(option) {
            let (ko, en) = (&needed.name.ko, &needed.name.en);
            let text = Bilingual::new(
                format!("이 설정의 전제조건이 충족되지 않았습니다!\n({ko})"),
                format!("Prerequisite for this option not met!\n({en})"),
            );
            return self.say(text);
        }
        let is_number = matches!(
            option.kind,
            OptionKind::Int { .. } | OptionKind::Float { .. }
        );
        if key == KeyCode::Enter && is_number {
            // The old value is the start, so a small change needs few keys.
            self.number = Some(Line::new(&self.value(option).to_string(), 10));
            return;
        }
        let up = !matches!(key, KeyCode::Left | KeyCode::Char('h' | '4'));
        let value = next(option, self.value(option), up);
        self.set(i, value);
    }

    fn set(&mut self, i: usize, value: OptionValue) {
        let option = &self.options[i];
        if value == option.default {
            self.setup.options.remove(option.id);
        } else {
            self.setup.options.insert(option.id.to_owned(), value);
        }
    }

    /// Take a typed number. BN puts the default in place of a number out of
    /// range; here the player learns the range and keeps the old value.
    fn typed(&mut self, i: usize, text: &str) {
        if text.is_empty() {
            return;
        }
        let id = self.options[i].id;
        let mut setup = self.setup.clone();
        match setup.set_option(id, &text.replace(',', ".")) {
            Ok(()) => {
                let value = setup.options.remove(id).expect("the option was set");
                self.set(i, value);
            }
            Err(why) => self.say(why),
        }
    }

    /// The description with the default and the range.
    fn tooltip(&self, row: Row) -> String {
        let option = match row {
            Row::Blank => return String::new(),
            Row::Group(i) => {
                let group = self.options[i].group.as_ref();
                let text = group.map(|group| self.text(&group.description));
                return text.unwrap_or_default().to_owned();
            }
            Row::Option(i) => &self.options[i],
        };
        let name = |value: &OptionValue| self.value_name(option, value);
        let default = name(&option.default);
        let limits = match option.kind {
            OptionKind::Bool => None,
            OptionKind::Int { min, max, .. } => {
                Some((OptionValue::Int(min), OptionValue::Int(max)))
            }
            OptionKind::Float { min, max, .. } => {
                Some((OptionValue::Float(min), OptionValue::Float(max)))
            }
            OptionKind::Choice => {
                let choices = option.choices.iter().map(|choice| self.text(&choice.name));
                let choices = choices.collect::<Vec<_>>().join(", ");
                let text = self.text(&option.description);
                let (ko, en) = (
                    format!("{text} #기본값: {default} - 선택값: {choices}"),
                    format!("{text} #Default: {default} - Values: {choices}"),
                );
                return self.language.text(&ko, &en).to_owned();
            }
        };
        let text = self.text(&option.description);
        let (ko, en) = match limits {
            None => (
                format!("{text} #기본값: {default}"),
                format!("{text} #Default: {default}"),
            ),
            Some((min, max)) => {
                let (min, max) = (name(&min), name(&max));
                (
                    format!("{text} #기본값: {default} - 최소: {min}, 최대: {max}"),
                    format!("{text} #Default: {default} - Min: {min}, Max: {max}"),
                )
            }
        };
        self.language.text(&ko, &en).to_owned()
    }

    pub(super) fn draw_options(&self, canvas: &mut Canvas, area: Area) {
        let Area {
            left,
            right,
            height,
        } = area;
        let rows = self.rows();
        let tooltip = self.tooltip(rows.get(self.option).copied().unwrap_or(Row::Blank));
        let tooltip = wrap(&vec![(tooltip, WHITE)], right - left);
        for (y, line) in (3..7).zip(&tooltip) {
            canvas.spans((left, y), right, line);
        }
        // The numbers, the names and the values stand between lines.
        let names = left + 4;
        let values = (left + 60).min(right - 18);
        let (top, bottom) = (8, height - 1);
        canvas.across(7, (left, right));
        canvas.print((left - 1, 7), left, "├", LIGHT_GRAY);
        canvas.print((right, 7), right + 1, "┤", LIGHT_GRAY);
        for x in [names, values] {
            canvas.print((x, 7), x + 1, "┬", LIGHT_GRAY);
            canvas.down(x, (top, bottom));
            canvas.print((x, bottom), x + 1, "┴", LIGHT_GRAY);
        }
        let room = bottom - top;
        let first = first_row(self.option, room, rows.len());
        for (i, &row) in rows.iter().enumerate().skip(first).take(room) {
            let y = top + i - first;
            canvas.print((left + 1, y), names, &(i + 1).to_string(), WHITE);
            let chosen = i == self.option;
            if chosen {
                canvas.print((names + 1, y), values, ">>", YELLOW);
            }
            let (option, inside) = match row {
                Row::Blank => continue,
                Row::Group(i) => {
                    let Some(group) = &self.options[i].group else {
                        continue;
                    };
                    let sign = if self.open.contains(group.id) {
                        '-'
                    } else {
                        '+'
                    };
                    let name = format!("{sign} {}", self.text(&group.name));
                    canvas.trim((names + 4, y), values - 1, &name, WHITE);
                    continue;
                }
                Row::Option(i) => (&self.options[i], self.options[i].group.is_some()),
            };
            let value = self.value(option);
            let idle = option.fixed.is_some() || self.lacks(option).is_some();
            let ink = if idle { LIGHT_GRAY } else { WHITE };
            let x = names + if inside { 6 } else { 4 };
            canvas.trim((x, y), values - 1, self.text(&option.name), ink);
            if let Some(line) = self.number.as_ref().filter(|_| chosen) {
                line.draw(canvas, (values + 2, y), right);
                continue;
            }
            let off = *value == OptionValue::Bool(false)
                || matches!(value, OptionValue::Text(id) if id == "off" || id == "disabled");
            let ink = match (idle, off) {
                (true, _) => LIGHT_GRAY,
                (false, true) => LIGHT_RED,
                (false, false) => LIGHT_GREEN,
            };
            let mut text = self.value_name(option, value);
            if let Some(fix) = &option.fixed {
                text += &format!(" [{}]", fix.mod_id.as_deref().unwrap_or("bn"));
            }
            let ink = if chosen { ink.hilite() } else { ink };
            canvas.trim((values + 2, y), right, &text, ink);
        }
    }
}
