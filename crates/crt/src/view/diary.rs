//! What the diary panel displays: one row per dated page, change summary, and
//! full wrapped text in the passage area.
use super::{
    panels::{ListPanel, PanelRow, Passage},
    Language,
};
use crate::{
    controls::{PanelMenu, Session},
    mission::{format_change, format_date},
};

pub(crate) const ID: &str = "diary";
pub(crate) const EXPORT: char = 'x';
/// Row id for "No" on the diary delete confirmation page (safe JS integer).
pub(crate) const KEEP_ROW: u64 = 1 << 50;

fn snippet(text: &str) -> String {
    let first = text.lines().next().unwrap_or("").trim();
    if first.is_empty() {
        String::new()
    } else {
        first.to_owned()
    }
}

pub(crate) fn content(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let diary = &game.mission.diary;
    let data = game.mission.world.map().catalog();
    let exact = game.mission.world.shows_exact_time();
    if let Some(confirm) = menu.pages.last() {
        let mut list = ListPanel::new(
            ID,
            tr(
                "이 쪽을 일지에서 지울까요?",
                "Delete this page from the diary?",
            ),
        );
        if let Some(page) = diary.page(confirm.key) {
            let when = match (game.mission.calendar(), exact) {
                (Some(calendar), false) => language.full_date_approx(calendar, page.moves),
                (calendar, _) => format_date(page.moves, calendar, language),
            };
            let mut paragraphs = vec![format!("#{}  {when}", page.id)];
            let changes = diary.changes(page.id);
            if !changes.is_empty() {
                paragraphs.push(
                    changes
                        .iter()
                        .map(|c| format_change(c, language, data))
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
            if !page.text.is_empty() {
                for p in page.text.lines() {
                    paragraphs.push(p.to_owned());
                }
            }
            list.passage = Some(Passage {
                paragraphs,
                words: [tr("줄", "line").to_owned(), tr("쪽", "page").to_owned()],
                ..Passage::default()
            });
            let mut yes = PanelRow::new(page.id, [tr("예", "Yes").to_owned()]);
            yes.shortcut = Some('y');
            let mut no = PanelRow::new(KEEP_ROW, [tr("아니오", "No").to_owned()]);
            no.shortcut = Some('n');
            list.rows.push(yes);
            list.rows.push(no);
            list.action('.', tr("선택", "Select"));
            list.query_yn(KEEP_ROW, language);
        }
        list.empty = Some(tr("아직 쓴 쪽이 없습니다.", "No diary pages yet.").to_owned());
        return list;
    }
    let mut list = ListPanel::new(ID, tr("일지", "Diary"));
    for page in diary.pages() {
        let when = match (game.mission.calendar(), exact) {
            (Some(calendar), false) => language.full_date_approx(calendar, page.moves),
            (calendar, _) => format_date(page.moves, calendar, language),
        };
        let preview = snippet(&page.text);
        let label = if preview.is_empty() {
            tr("(빈 쪽)", "(empty)").to_owned()
        } else {
            preview
        };
        let mut row = PanelRow::new(page.id, [format!("#{}", page.id), when, label]);
        let changes = diary
            .changes(page.id)
            .into_iter()
            .map(|c| format_change(&c, language, data))
            .collect::<Vec<_>>();
        row.detail = if changes.is_empty() {
            tr("변화 없음", "No changes").to_owned()
        } else {
            changes.join(" · ")
        };
        row.terms.push(page.text.clone());
        list.rows.push(row);
    }

    if let Some(page) = menu.row.and_then(|id| diary.page(id)) {
        let mut paragraphs = Vec::new();
        let changes = diary.changes(page.id);
        if !changes.is_empty() {
            let line = changes
                .iter()
                .map(|c| format_change(c, language, data))
                .collect::<Vec<_>>()
                .join(", ");
            paragraphs.push(line);
        }
        if !page.text.is_empty() {
            for p in page.text.lines() {
                paragraphs.push(p.to_owned());
            }
        }
        if !paragraphs.is_empty() {
            list.passage = Some(Passage {
                paragraphs,
                words: [tr("줄", "line").to_owned(), tr("쪽", "page").to_owned()],
                ..Passage::default()
            });
        }
    }

    list.empty = Some(tr("아직 쓴 쪽이 없습니다.", "No diary pages yet.").to_owned());
    list.action('n', tr("새 페이지", "New page"));
    if !diary.is_empty() {
        list.action('e', tr("고치기", "Edit"));
        list.action('a', tr("덧붙이기", "Append"));
        list.action('d', tr("삭제", "Delete"));
    }
    list.action(EXPORT, tr("내보내기", "Export"));
    list.whole = vec!['n', EXPORT];
    list
}
