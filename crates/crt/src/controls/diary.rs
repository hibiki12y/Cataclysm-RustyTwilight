//! The diary panel: add dated pages, record progression deltas automatically,
//! edit or append Korean/English free text via `Step::Text`, delete pages, and
//! export plain text next to the save.
use anyhow::{bail, ensure, Context, Result};
use crt_core::gates;

use super::{
    panels::{Deed, PanelMenu, Said, Step, NO_ROW, TEXT_LIMIT},
    PanelDef, Session,
};
use crate::{
    messages::Message,
    mission::Diary,
    view::{
        diary::{content, EXPORT, ID, KEEP_ROW},
        marks::Tone,
    },
};

const BODY: &str = "body";
const MORE: &str = "more";
const NEW: char = 'n';
const EDIT: char = 'e';
const APPEND: char = 'a';
const DELETE: char = 'd';

pub(crate) fn next_row(diary: &Diary, menu: &PanelMenu, row: u64, deed: &Deed) -> u64 {
    if matches!(deed, Deed::Act('.')) && menu.pages.last().is_some() {
        if row == KEEP_ROW {
            return 0;
        }
        let pages = diary.pages();
        if let Some(idx) = pages.iter().position(|p| p.id == row) {
            return pages
                .get(idx + 1)
                .or_else(|| idx.checked_sub(1).and_then(|i| pages.get(i)))
                .map_or(0, |p| p.id);
        }
        return 0;
    }
    row
}

pub(crate) const PANEL: PanelDef = PanelDef {
    id: ID,
    key: None,
    label: ("일지", "Diary"),
    available: |game| game.mission.world.in_wave(gates::MISC_DIARY),
    open: |_| Step::Free,
    content,
    choose,
};

fn prefix_within(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

fn choose(game: &mut Session, row: u64, deed: &Deed) -> Result<Step> {
    match deed {
        Deed::Act(NEW) => {
            let profile = game.mission.character().cloned();
            let id = game
                .mission
                .diary
                .new_page(&game.mission.world, profile.as_ref());
            if game.panel().is_some_and(|p| p.id == ID) {
                game.panel.row = Some(id);
            }
            game.tell(Message::new(
                Tone::Good,
                "새 쪽을 썼습니다.",
                "Added a diary page.",
            ));
            Ok(Step::Changed)
        }
        Deed::Act(EXPORT) => {
            let Some(dir) = game.export_dir() else {
                return Err(Said(Message::new(
                    Tone::Warn,
                    "내보낼 저장 폴더가 없습니다.",
                    "No save directory is available for export.",
                ))
                .into());
            };
            game.mission
                .diary
                .export_to_dir(
                    dir,
                    game.mission.calendar(),
                    game.export_language(),
                    game.mission.world.map().catalog(),
                )
                .context("diary export failed")?;
            Err(Said(Message::new(
                Tone::Good,
                "일지를 텍스트 파일로 내보냈습니다.",
                "Exported diary to text file.",
            ))
            .into())
        }
        Deed::Act(EDIT) => {
            let page = game.mission.diary.page(row).context("no such diary page")?;
            let label = if page.text.len() > TEXT_LIMIT {
                ("앞부분 고치기 (뒷부분 유지)", "Edit start (tail kept)")
            } else {
                ("글 고치기", "Edit entry")
            };
            Ok(Step::Text {
                field: BODY,
                label,
                text: prefix_within(&page.text, TEXT_LIMIT),
                limit: TEXT_LIMIT,
            })
        }
        Deed::Act(APPEND) => {
            let _ = game.mission.diary.page(row).context("no such diary page")?;
            Ok(Step::Text {
                field: MORE,
                label: ("글 덧붙이기", "Append entry"),
                text: String::new(),
                limit: TEXT_LIMIT,
            })
        }
        Deed::Act(DELETE) => {
            if game.mission.world.in_wave(gates::W_DIARY_DELETE_CONFIRM)
                && game
                    .panel()
                    .is_some_and(|p| p.id == ID && p.pages.is_empty())
            {
                let _ = game.mission.diary.page(row).context("no such diary page")?;
                return Ok(Step::Page(row));
            }
            game.mission.diary.delete_page(row)?;
            game.tell(Message::new(
                Tone::Plain,
                "쪽을 지웠습니다.",
                "Deleted the diary page.",
            ));
            Ok(Step::Changed)
        }
        Deed::Act('.') => {
            let diary_open = game.panel().is_some_and(|p| p.id == ID);
            if row == KEEP_ROW {
                ensure!(
                    diary_open && !game.panel.pages.is_empty(),
                    "no delete confirmation is open"
                );
                let page = game.panel.pages.pop().context("no confirmation page")?;
                game.panel.row = Some(page.row).filter(|&r| r != NO_ROW);
                game.panel.read = 0;
                return Ok(Step::Free);
            }
            if diary_open && !game.panel.pages.is_empty() {
                ensure!(
                    game.panel.pages.last().is_some_and(|p| p.key == row),
                    "confirmation page mismatch"
                );
            }
            game.mission.diary.delete_page(row)?;
            if diary_open {
                game.panel.pages.pop();
                game.panel.row = None;
                game.panel.read = 0;
            }
            game.tell(Message::new(
                Tone::Plain,
                "쪽을 지웠습니다.",
                "Deleted the diary page.",
            ));
            Ok(Step::Changed)
        }
        Deed::Text { field, text } => {
            ensure!(text.len() <= TEXT_LIMIT, "text exceeds limit");
            match field.as_str() {
                BODY => {
                    // Preserve any appended tail beyond the single-command UTF-8
                    // edit prefix (#413).
                    let page = game.mission.diary.page(row).context("no such diary page")?;
                    let next = if page.text.len() > TEXT_LIMIT {
                        let shown = prefix_within(&page.text, TEXT_LIMIT);
                        if *text == shown {
                            page.text.clone()
                        } else {
                            format!("{text}{}", &page.text[shown.len()..])
                        }
                    } else {
                        text.clone()
                    };
                    game.mission.diary.set_text(row, next)?;
                    Ok(Step::Changed)
                }
                MORE => {
                    game.mission.diary.append_text(row, text)?;
                    Ok(Step::Changed)
                }
                _ => bail!("unknown diary field"),
            }
        }
        _ => bail!("unsupported diary action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        checkpoint,
        controls::panels::Deed,
        mission::{DiaryChange, Mission},
        tests::catalog,
        view::{panels, Language},
    };
    use crt_core::Wave;
    use std::path::PathBuf;

    fn world_data() -> &'static (crt_core::Catalog, crt_core::MapLibrary) {
        static DATA: std::sync::OnceLock<(crt_core::Catalog, crt_core::MapLibrary)> =
            std::sync::OnceLock::new();
        DATA.get_or_init(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
            crt_core::Catalog::load_with_maps(&root).unwrap()
        })
    }

    fn session(wave: bool) -> Session<'static> {
        let (data, maps) = world_data();
        if wave {
            let mission = crate::mission::Start {
                campaign: true,
                seed: Some(42),
                survivor: Some(crt_core::Survivor::new(data)),
                ..Default::default()
            }
            .build(data, Some(maps))
            .unwrap();
            return Session::new(mission);
        }
        Session::new(Mission::new(data).unwrap())
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("crt-diary-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A diary is gated on `MISC_DIARY`: before its wave it is unavailable.
    #[test]
    fn diary_waits_for_its_wave() {
        let s = session(false);
        assert!(!(PANEL.available)(&s));
        let s = session(true);
        assert!((PANEL.available)(&s));
    }

    /// Creating a second page automatically records stat and skill deltas
    /// since the previous page, and deleting removes only the chosen page.
    #[test]
    fn new_page_records_deltas_since_previous() {
        let mut s = session(true);
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        assert_eq!(s.mission.diary.pages().len(), 1);
        let p1 = s.mission.diary.pages()[0].id;
        assert!(s.mission.diary.changes(p1).is_empty());

        // Also verify mutation/kill deltas don't depend on campaign setup.
        let mut plain = Mission::new(catalog()).unwrap().world;
        plain.enable_wave(Wave::CURRENT).unwrap();
        let mut s2 = Session::new(Mission::new(catalog()).unwrap());
        s2.mission.world.enable_wave(Wave::CURRENT).unwrap();
        let _ = s2.mission.diary.new_page(&plain, None);
        let mut progressed = crt_core::Survivor::new(catalog());
        progressed.strength = 10;
        progressed.melee = 1;
        let mut w2 = Mission::new(catalog()).unwrap().world;
        w2.set_survivor(progressed).unwrap();
        let p2 = s2.mission.diary.new_page(&w2, None);
        let changes = s2.mission.diary.changes(p2);
        assert!(changes.contains(&DiaryChange::Stat {
            label: ("힘", "STR"),
            from: 8,
            to: 10,
        }));
        assert!(changes.contains(&DiaryChange::Skill {
            id: "melee".to_owned(),
            from: 0,
            to: 1,
        }));

        // Deleting requires confirmation on the active wave (#509).
        s.choose(ID, p1, Deed::Act(DELETE)).unwrap();
        assert_eq!(s.mission.diary.pages().len(), 1);
        s.choose(ID, p1, Deed::Act('.')).unwrap();
        assert_eq!(s.mission.diary.pages().len(), 0);
    }

    /// What: creating a new diary page selects it immediately so Append/Edit
    /// target the new page (#508), and Delete opens a BN-style Yes/No
    /// confirmation defaulting to No where cancelling preserves the entry and
    /// confirming deletes and selects a neighbor (#509). Older-wave replays of
    /// `Deed::Act(DELETE)` still delete directly.
    /// Why: BN `src/diary_ui.cpp:349-360` selects new pages and confirms delete.
    /// How: drive the panel through `choose` and `view::panels::answering`.
    #[test]
    fn new_page_selects_created_row_and_delete_requires_confirmation() {
        let mut s = session(true);
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        let p1 = s.mission.diary.pages()[0].id;
        assert_eq!(s.panel().unwrap().row, Some(p1));
        s.choose(
            ID,
            p1,
            Deed::Text {
                field: BODY.into(),
                text: "Arrived.".into(),
            },
        )
        .unwrap();

        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        let p2 = s.mission.diary.pages()[1].id;
        assert_eq!(s.panel().unwrap().row, Some(p2));
        // Appending using the currently selected row writes to page 2, not page 1.
        let selected = s.panel().unwrap().row.unwrap();
        s.choose(
            ID,
            selected,
            Deed::Text {
                field: MORE.into(),
                text: "Packed bandages.".into(),
            },
        )
        .unwrap();
        assert_eq!(s.mission.diary.page(p1).unwrap().text, "Arrived.");
        assert_eq!(s.mission.diary.page(p2).unwrap().text, "Packed bandages.");

        // First `d` opens confirmation page defaulting to No without deleting.
        s.choose(ID, p2, Deed::Act(DELETE)).unwrap();
        assert_eq!(s.mission.diary.pages().len(), 2);
        let confirm_ko = panels::current(&s, Language::Ko).expect("confirm ko");
        assert_eq!(confirm_ko.title, "이 쪽을 일지에서 지울까요?");
        assert_eq!(
            confirm_ko.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
            vec![p2, KEEP_ROW]
        );
        let confirm_en = panels::current(&s, Language::En).expect("confirm en");
        assert_eq!(confirm_en.title, "Delete this page from the diary?");
        assert_eq!(panels::selected(&s), Some(KEEP_ROW));

        // Esc via production `answering` keeps page 2 and restores selection.
        let cmd = panels::answering(&s, crate::client::Command::Back {});
        match cmd {
            crate::client::Command::Choose { panel, row, action } => {
                s.pick(&panel, row, action).unwrap();
            }
            other => panic!("expected Choose cancel, got {other:?}"),
        }
        assert_eq!(s.mission.diary.pages().len(), 2);
        assert!(s.panel().unwrap().pages.is_empty());
        assert_eq!(s.panel().unwrap().row, Some(p2));

        // Re-open confirmation and confirm with 'y' via `answering`.
        s.choose(ID, p2, Deed::Act(DELETE)).unwrap();
        let cmd = panels::answering(&s, crate::client::Command::Key { key: 'y' });
        match cmd {
            crate::client::Command::Choose { panel, row, action } => {
                s.pick(&panel, row, action).unwrap();
            }
            other => panic!("expected Choose confirm, got {other:?}"),
        }
        assert_eq!(s.mission.diary.pages().len(), 1);
        assert_eq!(s.mission.diary.pages()[0].id, p1);
        assert!(s.panel().unwrap().pages.is_empty());
        assert_eq!(s.panel().unwrap().row, Some(p1));

        // Outside the open panel (as during replay), `Deed::Act(DELETE)` still deletes.
        s.cancel();
        let def = &PANEL;
        assert_eq!(
            (def.choose)(&mut s, p1, &Deed::Act(DELETE)).unwrap(),
            Step::Changed
        );
        assert!(s.mission.diary.is_empty());
    }

    /// Korean free text can be entered and edited, and pages longer than 2048
    /// bytes can be built across multiple `Step::Text` append entries and
    /// survive a checkpoint save/restore round-trip.
    #[test]
    fn korean_and_long_pages_persist_across_checkpoint() {
        let mut s = session(true);
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        let id = s.mission.diary.pages()[0].id;

        s.choose(
            ID,
            id,
            Deed::Text {
                field: BODY.into(),
                text: "오늘 대피소에서 살아남았다.".into(),
            },
        )
        .unwrap();
        assert_eq!(
            s.mission.diary.page(id).unwrap().text,
            "오늘 대피소에서 살아남았다."
        );

        let chunk = "가".repeat(600); // 1800 UTF-8 bytes (< 2048)
        s.choose(
            ID,
            id,
            Deed::Text {
                field: MORE.into(),
                text: chunk.clone(),
            },
        )
        .unwrap();
        s.choose(
            ID,
            id,
            Deed::Text {
                field: MORE.into(),
                text: chunk.clone(),
            },
        )
        .unwrap();
        let expected_len = "오늘 대피소에서 살아남았다.".len() + chunk.len() * 2;
        assert!(expected_len > TEXT_LIMIT);
        assert_eq!(s.mission.diary.page(id).unwrap().text.len(), expected_len);

        let (data, maps) = world_data();
        let bytes = checkpoint::encode(data, &s).unwrap();
        let restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(restored.mission.diary, s.mission.diary);
    }

    /// Exporting writes `diary.txt` into the launcher-supplied directory and
    /// never prints the filesystem path in the notice. Without a directory it
    /// refuses without writing to cwd or HOME.
    #[test]
    fn export_writes_to_launcher_dir_without_leaking_path() {
        let mut s = session(true);
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        let id = s.mission.diary.pages()[0].id;
        s.choose(
            ID,
            id,
            Deed::Text {
                field: BODY.into(),
                text: "내보내기 시험".into(),
            },
        )
        .unwrap();

        // Without an export directory, export refuses cleanly.
        let err = s.choose(ID, 0, Deed::Act(EXPORT));
        assert!(err.is_err());

        let dir = temp_dir("export");
        s.set_export_dir(Some(&dir));
        let err = s.choose(ID, 0, Deed::Act(EXPORT)).unwrap_err();
        let said = err.downcast_ref::<Said>().expect("notice");
        let text = said.0.text(Language::En);
        assert!(!text.contains(&dir.to_string_lossy().to_string()));
        let written = std::fs::read_to_string(dir.join("diary.txt")).unwrap();
        assert!(written.contains("내보내기 시험"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// What: a page carries the date and the time of the calendar, on the
    /// screen and in the exported file. Why: BN `diary::new_page` keeps
    /// `calendar::turn`, but every first page said day 1, 00:00. How: write one
    /// page at the start of spring 16 at 8:00 and one after a second.
    /// Diary list rows redact exact wall-clock HH:MM:SS when the survivor has no watch
    /// (matching memorial.rs), while saved `page.moves` and `diary.txt` export stay exact.
    #[test]
    fn diary_view_hides_exact_time_without_a_watch() {
        let mut s = session(true);
        assert!(!s.mission.world.shows_exact_time());
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        for (language, shown, hidden) in [
            (Language::En, "Year 1, Spring, day 16 Morning", "08:00:00"),
            (Language::Ko, "1년차, 봄, 16일 아침", "08:00:00"),
        ] {
            let list = panels::current(&s, language).expect("diary panel");
            let row = &list.rows[0];
            assert!(
                row.cells.iter().any(|c| c.contains(shown)),
                "{:?}",
                row.cells
            );
            assert!(
                row.cells.iter().all(|c| !c.contains(hidden)),
                "{:?}",
                row.cells
            );
        }
        let dir = temp_dir("approx");
        s.set_export_dir(Some(&dir));
        s.set_export_language(Language::En);
        assert!(s.choose(ID, 0, Deed::Act(EXPORT)).unwrap_err().is::<Said>());
        let text = std::fs::read_to_string(dir.join("diary.txt")).unwrap();
        assert!(text.contains("Year 1, Spring, day 16 08:00:00"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_page_has_the_date_of_the_calendar() {
        let mut s = session(true);
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        s.cancel();
        s.key('.').unwrap();
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        let exact = s.mission.world.shows_exact_time();
        for (language, exact_dates, approx_dates) in [
            (
                Language::En,
                [
                    "Year 1, Spring, day 16 08:00:00",
                    "Year 1, Spring, day 16 08:00:01",
                ],
                [
                    "Year 1, Spring, day 16 Morning",
                    "Year 1, Spring, day 16 Morning",
                ],
            ),
            (
                Language::Ko,
                ["1년차, 봄, 16일 08:00:00", "1년차, 봄, 16일 08:00:01"],
                ["1년차, 봄, 16일 아침", "1년차, 봄, 16일 아침"],
            ),
        ] {
            let list = panels::current(&s, language).expect("diary panel");
            let view_dates = if exact { exact_dates } else { approx_dates };
            for (row, date) in list.rows.iter().zip(view_dates) {
                assert!(
                    row.cells.iter().any(|c| c.contains(date)),
                    "{:?}",
                    row.cells
                );
            }
            let dir = temp_dir("dates");
            s.set_export_dir(Some(&dir));
            s.set_export_language(language);
            assert!(s.choose(ID, 0, Deed::Act(EXPORT)).unwrap_err().is::<Said>());
            let text = std::fs::read_to_string(dir.join("diary.txt")).unwrap();
            assert!(exact_dates.iter().all(|date| text.contains(date)), "{text}");
            let _ = std::fs::remove_dir_all(&dir);
        }
        // With a watch carried, diary view rows show exact HH:MM:SS timestamps too.
        let mut watched = session(true);
        let watch = watched
            .mission
            .world
            .map()
            .catalog()
            .item_kind("wristwatch")
            .unwrap();
        watched.mission.world.give_starting_item(watch).unwrap();
        assert!(watched.mission.world.shows_exact_time());
        watched.open_panel(ID).unwrap();
        watched.choose(ID, 0, Deed::Act(NEW)).unwrap();
        watched.cancel();
        watched.key('.').unwrap();
        watched.open_panel(ID).unwrap();
        watched.choose(ID, 0, Deed::Act(NEW)).unwrap();
        for (language, exact_dates) in [
            (
                Language::En,
                [
                    "Year 1, Spring, day 16 08:00:00",
                    "Year 1, Spring, day 16 08:00:01",
                ],
            ),
            (
                Language::Ko,
                ["1년차, 봄, 16일 08:00:00", "1년차, 봄, 16일 08:00:01"],
            ),
        ] {
            let list = panels::current(&watched, language).expect("diary panel");
            for (row, date) in list.rows.iter().zip(exact_dates) {
                assert!(
                    row.cells.iter().any(|c| c.contains(date)),
                    "{:?}",
                    row.cells
                );
            }
        }
    }

    /// Verify the diary panel renders cleanly in KO and EN at both 56x21 and
    /// 80x24 without overflowing widths.
    #[test]
    fn diary_renders_in_ko_and_en_at_56x21_and_80x24() {
        let mut s = session(true);
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        let id = s.mission.diary.pages()[0].id;
        s.choose(
            ID,
            id,
            Deed::Text {
                field: BODY.into(),
                text: "첫날 기록: 물과 통조림 확보.".into(),
            },
        )
        .unwrap();
        for language in [Language::Ko, Language::En] {
            for (w, h) in [(56u16, 21u16), (80, 24)] {
                let panel = panels::current(&s, language).expect("diary panel");
                let rows = panels::rows(&panel, w, h);
                let text = rows
                    .iter()
                    .map(|row| crate::view::screen::plain(&row.line))
                    .collect::<Vec<_>>()
                    .join("\n");
                assert!(text.contains("일지") || text.contains("Diary"));
                for row in &rows {
                    let line = crate::view::screen::plain(&row.line);
                    assert!(
                        unicode_width::UnicodeWidthStr::width(line.as_str()) <= usize::from(w),
                        "{language:?} {w}x{h} overflow: {line}"
                    );
                }
            }
        }
    }

    /// Scrolling a long diary entry into a second passage page sets
    /// `panel.read > 0`; saving and restoring must succeed with `paged(ID)`
    /// returning true for the diary panel.
    #[test]
    fn scrolled_diary_saves_restores_and_pages() {
        let mut s = session(true);
        s.open_panel(ID).unwrap();
        s.choose(ID, 0, Deed::Act(NEW)).unwrap();
        let id = s.mission.diary.pages()[0].id;
        let long_text = (0..60)
            .map(|i| format!("Line {i}: surviving the shelter."))
            .collect::<Vec<_>>()
            .join(" ");
        s.choose(
            ID,
            id,
            Deed::Text {
                field: BODY.into(),
                text: long_text,
            },
        )
        .unwrap();
        assert!(s.paged(ID));
        s.key('>').unwrap();
        assert!(s.panel().unwrap().read > 0);
        let (data, maps) = world_data();
        let bytes = checkpoint::encode(data, &s).unwrap();
        let restored = checkpoint::decode_with_maps(&bytes, data, maps).unwrap();
        assert_eq!(restored.panel().unwrap().read, s.panel().unwrap().read);
        assert!(restored.paged(ID));
    }

    /// What: editing a diary page longer than `TEXT_LIMIT` preserves the
    /// hidden appended tail for both unchanged confirmations and edits to the
    /// visible prefix in ASCII and UTF-8 Korean. Why: #413 truncated pages to
    /// 2,048 bytes (2,046 bytes in Korean) on Enter. How: create >2,048-byte
    /// EN and KO pages via `BODY` + `MORE`, open `EDIT`, submit unchanged and
    /// edited prefixes, and assert the tail stays intact.
    #[test]
    fn editing_long_diary_page_preserves_appended_tail() {
        for (body, tail, replacement, marker) in [
            (
                "a".repeat(1500),
                format!("{}[END]", "b".repeat(600)),
                "Z",
                "[END]",
            ),
            (
                "가".repeat(500),
                format!("{}[끝]", "나".repeat(200)),
                "끝",
                "[끝]",
            ),
        ] {
            let mut s = session(true);
            s.open_panel(ID).unwrap();
            s.choose(ID, 0, Deed::Act(NEW)).unwrap();
            let id = s.mission.diary.pages()[0].id;
            s.choose(
                ID,
                id,
                Deed::Text {
                    field: BODY.into(),
                    text: body.clone(),
                },
            )
            .unwrap();
            s.choose(
                ID,
                id,
                Deed::Text {
                    field: MORE.into(),
                    text: tail.clone(),
                },
            )
            .unwrap();
            let original = s.mission.diary.page(id).unwrap().text.clone();
            assert!(original.len() > TEXT_LIMIT);

            s.choose(ID, id, Deed::Act(EDIT)).unwrap();
            let field = s.text_field().unwrap().clone();
            let (label, shown) = (field.label, field.text);
            assert!(label[1].contains("tail kept"), "{label:?}");
            // Confirming unchanged preserves the exact full text.
            s.choose(
                ID,
                id,
                Deed::Text {
                    field: BODY.into(),
                    text: shown.clone(),
                },
            )
            .unwrap();
            assert_eq!(s.mission.diary.page(id).unwrap().text, original);

            // Editing the last visible character keeps the hidden tail intact.
            let mut edited = shown;
            edited.pop();
            edited.push_str(replacement);
            s.choose(
                ID,
                id,
                Deed::Text {
                    field: BODY.into(),
                    text: edited.clone(),
                },
            )
            .unwrap();
            let after = &s.mission.diary.page(id).unwrap().text;
            assert!(after.starts_with(&edited));
            assert!(after.ends_with(marker), "{after}");
        }
    }

    /// What: diary panel summaries and `diary.txt` exports localize skills,
    /// traits/mutations, and monster kills instead of printing raw IDs (#415).
    /// Why: BN `src/diary.cpp:301-309,396-400,439-443` prints display names.
    /// How: call `format_change` in KO and EN on skill, mutation, and kill
    /// entries using the populated catalog and assert no raw IDs remain.
    #[test]
    fn diary_changes_use_localized_names_for_skills_traits_and_kills() {
        let (data, _) = world_data();
        let skill = DiaryChange::Skill {
            id: "firstaid".into(),
            from: 0,
            to: 3,
        };
        assert_eq!(
            crate::mission::format_change(&skill, Language::Ko, data),
            "응급치료 0->3"
        );
        assert_eq!(
            crate::mission::format_change(&skill, Language::En, data),
            "First Aid 0->3"
        );

        let trait_add = DiaryChange::MutationAdded("NIGHTVISION".into());
        let ko_trait = crate::mission::format_change(&trait_add, Language::Ko, data);
        let en_trait = crate::mission::format_change(&trait_add, Language::En, data);
        assert!(
            ko_trait.starts_with('+') && !ko_trait.contains("NIGHTVISION"),
            "{ko_trait}"
        );
        assert!(
            en_trait.starts_with('+') && !en_trait.contains("NIGHTVISION"),
            "{en_trait}"
        );

        let kill = DiaryChange::Kill {
            monster: "mon_zombie".into(),
            delta: 2,
        };
        let ko_kill = crate::mission::format_change(&kill, Language::Ko, data);
        let en_kill = crate::mission::format_change(&kill, Language::En, data);
        assert!(
            !ko_kill.contains("mon_zombie") && ko_kill.contains("+2 처치"),
            "{ko_kill}"
        );
        assert!(
            !en_kill.contains("mon_zombie") && en_kill.contains("+2 kill"),
            "{en_kill}"
        );
    }
}
