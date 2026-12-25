//! The list of BN's achievements. It is read only: reading it costs no time
//! and is not recorded. The rules are in `world::statistics::goals`.

use crt_core::{gates, AchievementState, AchievementView};

use super::{panels::ListPanel, panels::PanelRow, Language};
use crate::controls::{
    panels::{Deed, PanelDef, Step},
    PanelMenu, Session,
};

pub(crate) const PANEL: PanelDef = PanelDef {
    id: "achievements",
    key: None,
    label: ("업적", "Achievements"),
    // Also after the end, to read what happened.
    available: |game| game.mission.world.in_wave(gates::MISC_STATISTICS_GOALS),
    open: |_| Step::Free,
    content: list,
    choose,
};

fn choose(_: &mut Session, _: u64, _: &Deed) -> anyhow::Result<Step> {
    anyhow::bail!("no such action in the achievements")
}

fn badge(state: AchievementState, language: Language) -> &'static str {
    match state {
        AchievementState::Achieved { .. } => language.text("[달성]", "[DONE]"),
        AchievementState::Pending => language.text("[진행]", "[OPEN]"),
        AchievementState::Failed => language.text("[실패]", "[FAIL]"),
        AchievementState::Unachievable => language.text("[불가]", "[N/A]"),
    }
}

/// Completed ones first, then those still open, then the lost ones. A goal
/// whose prerequisite is missing stays hidden, as in BN.
fn shown(entries: &[AchievementView]) -> Vec<(usize, &AchievementView)> {
    let rank = |state| match state {
        AchievementState::Achieved { .. } => 0,
        AchievementState::Pending => 1,
        AchievementState::Failed => 2,
        AchievementState::Unachievable => 3,
    };
    let mut rows: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| !entry.hidden)
        .collect();
    rows.sort_by_key(|(_, entry)| rank(entry.state));
    rows
}

fn when(seconds: u64, language: Language) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    if language.korean() {
        format!("{days}일 {hours}시간 {minutes}분에 달성")
    } else {
        format!("completed at {days}d {hours}h {minutes}m")
    }
}

pub(crate) fn list(game: &Session, _: &PanelMenu, language: Language) -> ListPanel {
    let entries = game.mission.world.achievements().unwrap_or_default();
    let done = entries
        .iter()
        .filter(|e| matches!(e.state, AchievementState::Achieved { .. }))
        .count();
    let title = language.text("업적", "Achievements");
    let mut list = ListPanel::new("achievements", format!("{title} {done}/{}", entries.len()));
    list.rows = shown(&entries)
        .into_iter()
        .map(|(at, entry)| {
            let name = language.translate_inline_owned(&entry.name, None, None, None);
            let cells = [badge(entry.state, language).to_owned(), name.clone()];
            let mut row = PanelRow::new(at as u64 + 1, cells);
            let mut detail = vec![name];
            if let Some(desc) = entry.description.as_deref() {
                detail.push(language.translate_inline_owned(desc, None, None, None));
            }
            if let AchievementState::Achieved { at_seconds } = entry.state {
                detail.push(when(at_seconds, language));
            }
            row.detail = detail.join(" - ");
            row
        })
        .collect();
    list
}
