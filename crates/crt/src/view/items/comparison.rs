//! BN `game_menus::inv::compare`: the information of two items side by side.
//! Each figure is coloured against the same figure of the other item.
use crt_core::ItemInstance;
use serde::Serialize;
use unicode_width::UnicodeWidthStr;

use super::View;
use crate::{
    controls::Session,
    view::{fit_name, AMBER, DIM, MINT, PALE},
};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ComparedItem {
    name: String,
    /// BN repeats the name of the type when the item is called otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    description: String,
    lines: Vec<String>,
    figures: Vec<ComparedFigure>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ComparedFigure {
    pub(crate) name: String,
    pub(crate) value: String,
    /// Empty when the other item has no such figure.
    pub(crate) verdict: &'static str,
}

impl View {
    pub(super) fn compared_items(&self, session: &Session) -> Option<[ComparedItem; 2]> {
        let [a, b] = session.compared_pair()?;
        let game = &session.mission;
        let item = |it: ItemInstance, other| {
            let name = self.listed_name(game, it).to_string();
            let kind = self.item(game, it.kind).1.to_owned();
            let details = self.inventory_details(session, game, it);
            ComparedItem {
                kind: (!name.contains(&kind)).then_some(kind),
                name,
                description: details.description,
                lines: details.lines,
                figures: self.compared_figures(game, it, other),
            }
        };
        Some([item(a, b), item(b, a)])
    }

    /// The terminal shows the figures of both items in two columns.
    pub(super) fn comparison_lines(
        &self,
        items: &[ComparedItem; 2],
        width: usize,
        rows: u16,
    ) -> Vec<String> {
        let half = (width - 3) / 2;
        let cell = |figure: Option<&ComparedFigure>| {
            let Some(figure) = figure else {
                return (String::new(), PALE);
            };
            let sign = match figure.verdict {
                "better" => "+",
                "worse" => "-",
                "equal" => "=",
                _ => " ",
            };
            let value = format!(" {}{sign}", figure.value);
            let name = fit_name(&figure.name, half.saturating_sub(value.width())).to_string();
            let gap = half.saturating_sub(name.width() + value.width());
            let color = match figure.verdict {
                "better" => MINT,
                "worse" => AMBER,
                _ => PALE,
            };
            (format!("{name}{}{value}", " ".repeat(gap)), color)
        };
        let row = |left: (String, u8), right: (String, u8)| {
            let gap = " ".repeat(half.saturating_sub(left.0.width()));
            format!(
                "  {}{gap} │ {}",
                self.paint(left.1, left.0),
                self.paint(right.1, right.0)
            )
        };
        let [a, b] = items;
        let title = |it: &ComparedItem| (fit_name(&it.name, half).to_string(), AMBER);
        let rule = self.paint(DIM, format!("  {}", "─".repeat(width)));
        let mut lines = vec![row(title(a), title(b)), rule.clone()];
        let count = a.figures.len().max(b.figures.len());
        let room = usize::from(rows).saturating_sub(5);
        lines.extend(
            (0..count.min(room)).map(|i| row(cell(a.figures.get(i)), cell(b.figures.get(i)))),
        );
        lines.push(rule);
        lines.push(format!("  {}", self.language.text("Esc 뒤로", "Esc back")));
        lines
    }
}
