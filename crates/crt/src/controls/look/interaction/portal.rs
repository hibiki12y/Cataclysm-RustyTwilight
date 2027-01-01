//! The menu of the portal under the Central Lab, BN
//! `iexamine::dimensional_portal`. Esc leaves it at any point.
use anyhow::{Context, Result};
use crt_core::{work::Offer, Point};

use super::{
    examine, stations::option, stations::LETTERS, Language, ListPanel, Page, PanelMenu, Session,
    EXAMINE,
};

const CLOSE: u64 = examine::TAKE + 81;
const ACTION: &str = "dimensional_portal";

fn choosing_bomb(menu: &PanelMenu) -> bool {
    matches!(menu.pages.as_slice(), [_, page] if page.key == CLOSE && page.row == CLOSE)
}

/// The jobs that throw a bomb, one for each kind that the survivor has.
fn bombs(jobs: &[Offer]) -> impl Iterator<Item = &Offer> {
    jobs.iter()
        .filter(|o| o.job.id == "portal_close" && o.plan.is_ok())
}

pub(super) fn valid_bombs(game: &Session, menu: &PanelMenu, at: Point) -> bool {
    choosing_bomb(menu)
        && game.mission.world.examine_action(at) == Some(ACTION)
        && bombs(&examine::offers(game, at)).next().is_some()
}

pub(super) fn list(
    game: &Session,
    at: Point,
    jobs: &[Offer],
    language: Language,
) -> Option<ListPanel> {
    if game.mission.world.examine_action(at) != Some(ACTION) {
        return None;
    }
    let sacrifice = jobs.iter().find(|o| o.job.id == "portal_sacrifice")?;
    let tr = |ko, en| language.text(ko, en);
    let mut list = ListPanel::new(EXAMINE.id, "");
    if choosing_bomb(&game.panel) {
        list.title = tr(
            "어떤 것을 사용해 포탈을 닫을까요?",
            "What to use to close the portal?",
        )
        .into();
        for (offer, key) in bombs(jobs).zip(LETTERS.chars()) {
            let name = language.work_label(game, offer)?;
            option(&mut list, offer.row(), key, &name);
            if let Some(note) = offer.plan.as_ref().ok()?.note.as_ref() {
                list.rows.last_mut()?.detail = language.said(note);
            }
        }
    } else {
        list.title = tr("포탈에 수행할 행동:", "What to do with the portal:").into();
        let name = |offer: &Offer| language.text(offer.job.name.0, offer.job.name.1);
        let close = jobs.iter().find(|o| o.job.id == "portal_close")?;
        option(&mut list, CLOSE, 'e', name(close));
        list.rows[0].enabled = close.plan.is_ok();
        list.rows[0].detail = tr("소형핵을 필요로 합니다", "Requires a nuclear explosive").into();
        option(&mut list, sacrifice.row(), 'Q', name(sacrifice));
        if let Ok(note) = sacrifice.plan.as_ref().map(|plan| &plan.note) {
            list.rows[1].detail = note.as_ref().map(|n| language.said(n)).unwrap_or_default();
        }
    }
    list.action('.', tr("선택", "Select"));
    Some(list)
}

impl Session<'_> {
    pub(super) fn portal_choice(
        &mut self,
        at: Point,
        jobs: &[Offer],
        menu: &ListPanel,
        row: u64,
        action: char,
    ) -> Result<()> {
        let row = menu
            .rows
            .iter()
            .find(|r| match action {
                '.' => r.id == row,
                key => r.shortcut == Some(key),
            })
            .filter(|r| r.enabled)
            .context("choose what to do with the portal")?
            .id;
        if row == CLOSE {
            self.panel.pages.push(Page { key: CLOSE, row });
            self.panel.row = bombs(jobs).next().map(Offer::row);
            self.panel.read = 0;
            self.panel.filter.clear();
            return Ok(());
        }
        let offer = jobs.iter().find(|o| o.row() == row);
        self.examine_work(at, offer.context("no such action at the portal")?)
    }

    /// BN says the same when either question is left without an answer.
    pub(in crate::controls) fn cancel_portal_menu(&mut self) -> bool {
        let at = self
            .panel()
            .filter(|m| m.id == EXAMINE.id && m.edit.is_none())
            .and_then(PanelMenu::examined_square);
        if at.and_then(|at| self.mission.world.examine_action(at)) != Some(ACTION) {
            return false;
        }
        self.examine_message("아무 것도 하지 않습니다.", "Never mind.");
        true
    }
}
