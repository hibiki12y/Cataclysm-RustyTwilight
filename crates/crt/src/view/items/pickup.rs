//! A terminal view of the same physical stacks and marks as the web picker.
//! A short terminal scrolls within a page and keeps the totals in view.
use super::{compact_measurements, fit_name, Session, View, AMBER, DANGER, DIM, MINT, PALE, RUST};
use crate::{
    controls::{Tie, PICKUP_PAGE},
    view::{fit_tail, BLUE},
};
use unicode_width::UnicodeWidthStr;

impl View {
    pub(in crate::view) fn pickup_lines(
        &self,
        session: &Session,
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let menu = &session.menu;
        let pickup = menu.pickup.as_ref().expect("pickup list");
        let world = &session.mission.world;
        let width = usize::from(cols.min(100)).saturating_sub(4);
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let rule = self.paint(DIM, line(&"─".repeat(width)));
        if let Some(question) = self.pickup_question(session) {
            let wrap = |text: &str| crate::view::panels::wrap(text, width);
            let mut lines = wrap(&question)
                .iter()
                .map(|s| self.paint(AMBER, line(s)))
                .collect::<Vec<_>>();
            lines.push(rule);
            for row in self.language.pickup_answers(session) {
                let moves = row.moves.map(|moves| format!(" | {moves}"));
                let text = format!("[{}] {}{}", row.key, row.label, moves.unwrap_or_default());
                lines.extend(wrap(&text).iter().map(|s| match row.enabled {
                    true => line(s),
                    false => self.paint(DIM, line(s)),
                }));
            }
            lines.push(line(tr("[Esc] 그만두기", "[Esc] Cancel pickup")));
            return lines;
        }
        if let Some(cargo) = pickup.choose_cargo() {
            let option = |selected, text: &str| {
                let arrow = if selected { ">" } else { " " };
                self.paint(
                    if selected { AMBER } else { PALE },
                    line(&format!("{arrow} {text}")),
                )
            };
            return vec![
                self.paint(
                    RUST,
                    line(tr("어디에서 주우시겠습니까?", "Pick up from where?")),
                ),
                rule,
                option(cargo, tr("[1] 짐칸", "[1] Cargo")),
                option(!cargo, tr("[2] 바닥", "[2] Ground")),
                line(tr(
                    "↑↓ 이동   Enter 선택   Esc 취소",
                    "↑↓ Move   Enter Select   Esc Cancel",
                )),
            ];
        }
        let (items, marked, load) = menu.pickup_sheet_rows(world);
        let cursor = items
            .iter()
            .position(|it| menu.id == Some(it.item.id))
            .unwrap_or(0);
        // The browser rounds up to tenths of a kg and hundredths of a litre.
        let kg = |mg: u64| {
            let n = mg.div_ceil(100_000);
            format!("{}.{}", n / 10, n % 10)
        };
        let litres = |ml: u64| {
            let n = ml.div_ceil(10);
            format!("{}.{:02}", n / 100, n % 100)
        };
        let overload = load.weight_mg > load.capacity_mg || load.volume_ml > load.storage_ml;
        let pending = match &pickup.extended {
            Some(prefix) => format!("`{prefix}_"),
            None if pickup.quantity > 0 => format!("{} {}_", tr("수량", "Qty"), pickup.quantity),
            None => tr("0-9 수량", "0-9 Qty").to_owned(),
        };
        let title = format!(
            "{} {}/{}   {pending}   / {} ",
            tr("줍기", "PICK"),
            cursor + 1,
            items.len(),
            tr("필터", "Filter")
        );
        let caret = if menu.editing { "_" } else { "" };
        let filter = fit_tail(
            &menu.filter,
            width.saturating_sub(title.width() + caret.len()),
        );
        let mut lines = vec![
            self.paint(RUST, line(&format!("{title}{filter}{caret}"))),
            self.paint(
                if overload { DANGER } else { MINT },
                line(&format!(
                    "{} {}/{} kg   {} {}/{} L",
                    tr("무게", "Wgt"),
                    kg(load.weight_mg),
                    kg(load.capacity_mg),
                    tr("부피", "Vol"),
                    litres(load.volume_ml),
                    litres(load.storage_ml)
                )),
            ),
            rule.clone(),
        ];
        let footer = if menu.editing {
            vec![line(tr(
                "Enter 필터 적용   Esc 이전 필터",
                "Enter Apply filter   Esc Restore filter",
            ))]
        } else if pickup.extended.is_some() {
            vec![line(tr(
                "글자 두 개로 선택   Esc 취소",
                "Type two row letters   Esc Cancel",
            ))]
        } else {
            vec![
                line(tr(
                    "↑↓/kj 이동   →/l 선택   ←/h 해제   , 전체",
                    "↑↓/kj Move   →/l Mark   ←/h Unmark   , All",
                )),
                line(tr(
                    "Tab 다음 쪽   / 필터   w 들기   W 착용",
                    "Tab Page   / Filter   w Wield   W Wear",
                )),
                line(&format!(
                    "Enter {} ({marked})   Esc {}   P {}",
                    tr("줍기", "Pick up"),
                    tr("취소", "Cancel"),
                    tr("저장", "Save")
                )),
            ]
        };
        // Three frame header lines, plus the rule above the controls.
        let room = usize::from(rows)
            .saturating_sub(4 + lines.len() + footer.len())
            .max(1);
        let page = cursor / PICKUP_PAGE * PICKUP_PAGE;
        let first = page.max((cursor + 1).saturating_sub(room));
        let end = items.len().min(page + PICKUP_PAGE).min(first + room);
        let mut quantity = self.pickup_quantities(&session.mission);
        for (i, stack) in items.iter().enumerate().take(end).skip(first) {
            let source = stack.source(world);
            let it = stack.item;
            let active = cursor == i;
            let arrow = if active { '>' } else { ' ' };
            let mark = if stack.marked == 0 {
                '-'
            } else if stack.marked == stack.units {
                '+'
            } else {
                '#'
            };
            let key = stack.hotkey(i);
            // P and R are reserved for save and restart in this client.
            let key = if key.contains(['p', 'P', 'r', 'R']) {
                ""
            } else {
                &key
            };
            let owner = if source.foreign_item(it.id).is_some() {
                "! "
            } else {
                ""
            };
            // BN marks what lies with a bag by the colour of this sign.
            let tie = if stack.tie.is_some() { '\\' } else { ' ' };
            let left = format!("{arrow} {key:<3}{tie}{mark} {owner}");
            let (mg, ml) = stack.dimensions(world, stack.units);
            let detail = quantity(stack);
            let amount = if stack.marked > 0 {
                format!("{}/{}", stack.marked, stack.units)
            } else if stack.units > 1 {
                format!("×{}", stack.units)
            } else {
                detail.clone()
            };
            let measurements = compact_measurements(mg, ml);
            let right = format!("  {amount:>6}  {measurements:>14}");
            let space = width.saturating_sub(left.width() + right.width());
            let plain = self.item(&session.mission, it.kind).1;
            let mut item_name = self.own_name(source, it.id, plain);
            if let Some((drink, servings)) = super::vessel_drink(source, it.id) {
                item_name.fill(&self.language.counted_item(source, drink, servings.into()));
            }
            let mut name = item_name.to_string();
            if amount != detail && !detail.starts_with('×') {
                name.push_str(&format!(" ({detail})"));
            }
            if source.item_favorite(it.id) {
                name.push_str(" *");
            }
            let name = fit_name(&name, space);
            let padding = " ".repeat(space.saturating_sub(name.width()));
            let color = if active {
                AMBER
            } else if stack.marked > 0 {
                MINT
            } else {
                PALE
            };
            let text = line(&format!("{left}{name}{padding}{right}"));
            let Some(tie) = stack.tie else {
                lines.push(self.paint(color, text));
                continue;
            };
            let (before, rest) = text.split_once('\\').unwrap_or((&text, ""));
            let sign = match tie {
                Tie::Whole => BLUE,
                Tie::Part => AMBER,
                Tie::Loose => DIM,
            };
            lines.push(format!(
                "{}{}{}",
                self.paint(color, before),
                self.paint(sign, "\\"),
                self.paint(color, rest)
            ));
        }
        lines.resize(
            lines.len() + room.saturating_sub(end - first),
            String::new(),
        );
        lines.push(rule);
        lines.extend(footer);
        lines
    }
}
