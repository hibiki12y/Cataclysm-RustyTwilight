//! Pages of tools that ask more than for a square or an item.

use anyhow::Result;
use crt_core::World;

use super::{page_row, PANEL};
use crate::{
    controls::{panels::Step, Session},
    view::{
        panels::{ListPanel, PanelRow, Passage},
        Language,
    },
};

/// Korean and English words made from the state of the game.
pub(super) type Words = (String, String);

/// The menus of one action. A row and a page are both a number that the page
/// of the action itself chooses. Page 0 opens first.
pub(super) struct Screen {
    /// Why the menu does not open.
    pub refused: fn(&World, u64) -> Option<Words>,
    /// Fill the open page. None for one that no longer exists.
    pub page: fn(&mut Page) -> Option<()>,
    pub choose: fn(&mut Session, &Pick) -> Result<Step>,
}

/// The chosen row of a tool.
pub(super) struct Pick {
    pub item: u64,
    pub action: &'static str,
    pub target: u64,
}

impl Pick {
    /// Open another page of the same tool.
    pub fn open(&self, page: u64) -> Result<Step> {
        use anyhow::Context;
        let row = page_row(self.item, self.action, page).context("item out of range")?;
        Ok(Step::Page(row))
    }
}

pub(super) struct Page<'a> {
    pub world: &'a World<'a>,
    pub language: Language,
    pub item: u64,
    pub action: &'static str,
    pub target: u64,
    pub list: ListPanel,
}

impl<'a> Page<'a> {
    pub fn new(world: &'a World<'a>, language: Language, pick: &Pick) -> Self {
        let mut list = ListPanel::new(PANEL.id, "");
        list.action('.', language.text("결정", "Choose"));
        Self {
            world,
            language,
            item: pick.item,
            action: pick.action,
            target: pick.target,
            list,
        }
    }

    pub fn title(&mut self, ko: &str, en: &str) {
        self.list.title = self.language.text(ko, en).to_owned();
    }

    /// A text above the rows, such as what a question is about.
    pub fn text(&mut self, paragraphs: Vec<String>) {
        self.list.passage = Some(Passage {
            paragraphs,
            ..Default::default()
        });
    }

    pub fn cells<T: Into<String>>(&mut self, target: u64, cells: impl IntoIterator<Item = T>) {
        let row = page_row(self.item, self.action, target);
        let row = row.map(|id| PanelRow::new(id, cells));
        self.list.rows.extend(row);
    }

    pub fn row(&mut self, target: u64, ko: &str, en: &str) {
        let text = self.language.text(ko, en).to_owned();
        self.cells(target, [text]);
    }

    /// The filter finds the last row by this too.
    pub fn term(&mut self, text: &str) {
        if let Some(row) = self.list.rows.last_mut() {
            row.terms.push(text.to_owned());
        }
    }

    /// Whether the last row can be chosen.
    pub fn enable(&mut self, enabled: bool) {
        if let Some(row) = self.list.rows.last_mut() {
            row.enabled = enabled;
        }
    }

    /// BN `query_yn`, which starts on No. The answer no closes the menu.
    pub fn query_yn(&mut self, yes: u64) {
        self.yes_no(yes);
        if let Some(no) = page_row(self.item, self.action, super::NO) {
            self.list.query_yn(no, self.language);
        }
    }

    /// The question of a Lua script, which starts on Yes.
    pub fn yes_no(&mut self, yes: u64) {
        self.row(yes, "예", "Yes");
        self.row(super::NO, "아니오", "No");
    }
}
