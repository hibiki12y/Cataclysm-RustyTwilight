//! BN's mission list reads accepted jobs independently of the conversation cursor.
use super::{
    fit_name, seconds, wrap_dialogue, Goal, Language, Session, View, World, AMBER, DIM, MINT, PALE,
    RUST,
};
use crate::controls::{MissionEntry, MissionTab};
use crt_core::community::{MissionDefinition, REFUGEE_MISSION};
use unicode_width::UnicodeWidthStr;

fn definition<'a>(world: &'a World<'_>, entry: &MissionEntry<'_>) -> Option<&'a MissionDefinition> {
    match entry {
        MissionEntry::Opening(q) => world.mission_definition(&q.id),
        MissionEntry::Refuge(_) => world.mission_definition(REFUGEE_MISSION),
        MissionEntry::Assignment(npc, index, _) => world.npc_quest_at(npc.id, *index),
    }
}

impl Language {
    fn journal_name(self, world: &World<'_>, entry: &MissionEntry<'_>) -> String {
        if matches!(entry, MissionEntry::Refuge(_)) {
            return self
                .text("피난민 센터로 이동", "Reach Refugee Center")
                .into();
        }
        let Some(def) = definition(world, entry).filter(|def| !def.name.trim().is_empty()) else {
            return self.text("임무", "Mission").into();
        };
        self.creation_description("mission", &def.name, None, false)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn journal_notes(
        self,
        session: &Session,
        tab: MissionTab,
        entry: &MissionEntry<'_>,
    ) -> Vec<String> {
        let game = &session.mission;
        let world = &game.world;
        let data = world.map().catalog();
        let tr = |ko, en| self.text(ko, en);
        let active = tab == MissionTab::Active;
        let mut notes = Vec::new();
        let Some(def) = definition(world, entry) else {
            return notes;
        };
        match entry {
            MissionEntry::Opening(_) | MissionEntry::Refuge(_) => {
                if matches!(entry, MissionEntry::Opening(_)) {
                    notes.push(tr("시작 임무", "Starting mission").into());
                }
                if active {
                    // The pursuer's spawn is known to mapgen but not to the survivor.
                    // Use only public mission markers, including for terrain names.
                    let marker = world.scenario_marker(&def.id);
                    let status = match entry {
                        MissionEntry::Refuge(q) if !game.scenario_world() => self.region_bearing(
                            game.region_coord(),
                            crt_core::overmap::RegionCoord::new(q.region, 0),
                        ),
                        _ => self.opening_status(game, &def.id, &def.goal),
                    };
                    match &def.goal {
                        Goal::Assignment(_) | Goal::Visit(_)
                            if game.scenario_world() && marker.is_none() =>
                        {
                            notes.push(status.into());
                        }
                        Goal::Assignment(job) => {
                            let site = self.named(data, crt_core::Named::OvermapTerrain, &job.map);
                            notes.push(format!("{site} · {status}"));
                        }
                        _ => notes.push(format!("{} · {status}", self.opening_goal(data, def))),
                    }
                    if let Some([x, y, z]) = marker {
                        let [px, py] = world.atlas_position();
                        notes.push(format!("{} ({x},{y}) Z{z:+}", tr("목표", "Target")));
                        notes.push(format!(
                            "{} ({px},{py}) Z{:+}",
                            tr("현재 위치", "You"),
                            world.elevation()
                        ));
                    }
                }
            }
            MissionEntry::Assignment(npc, index, q) => {
                notes.push(format!(
                    "{}  {}",
                    tr("의뢰인", "For"),
                    self.resident_name(&npc.name)
                ));
                if active {
                    if let Some(deadline) = q.deadline {
                        notes.push(format!(
                            "{}  {}s",
                            tr("남은 시간", "Time remaining"),
                            seconds(deadline.saturating_sub(world.elapsed_moves()))
                        ));
                    }
                    let goal = if let Some(hint) = session.native_mission_hint(npc, q) {
                        // Preserve the entire clue. The detail pane will wrap it.
                        self.native_mission_goal(&hint, usize::MAX)
                    } else if let Some(target) =
                        q.native_uid.and_then(|uid| world.native_objective(uid))
                    {
                        self.native_goal(data, &target)
                    } else if *index == 0 && world.quest_ready(npc.id) {
                        tr("보고 가능", "Report ready").into()
                    } else if game.scenario_world()
                        && matches!(def.goal, Goal::Assignment(_) | Goal::Person { .. })
                        && world.scenario_marker(&def.id).is_none()
                    {
                        tr("위치 미상", "Unknown location").into()
                    } else {
                        self.mission_goal(data, &def.goal, q.kills, def.kills)
                    };
                    notes.push(goal);
                }
            }
        }
        let mut summary = self.translate_block(&def.description, None);
        for gift in &def.rewards {
            summary = summary.replace(
                &format!("<reward_count:{}>", gift.item),
                &gift.count.to_string(),
            );
        }
        if !summary.trim().is_empty() && !summary.contains("<reward_count:") {
            notes.push(world.mission_text(&summary).into_owned());
        }
        notes
    }
}

/// BN `list_missions_ui`: the accepted jobs on the left, one of them on the
/// right. The terminal shows the same as text rows.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct JournalSheet {
    pub tabs: [&'static str; 3],
    pub active: usize,
    pub names: Vec<String>,
    pub selected: usize,
    pub notes: Vec<String>,
    pub empty: &'static str,
}

fn empty_text(tab: MissionTab, language: Language) -> &'static str {
    let (ko, en) = match tab {
        MissionTab::Active => ("진행 중인 임무가 없습니다.", "You have no active missions!"),
        MissionTab::Completed => (
            "완료한 임무가 없습니다.",
            "You haven't completed any missions!",
        ),
        MissionTab::Failed => (
            "실패한 임무가 없습니다.",
            "You haven't failed any missions!",
        ),
    };
    language.text(ko, en)
}

pub(crate) fn sheet(session: &Session, language: Language) -> Option<JournalSheet> {
    if session.mode != crate::controls::Mode::Community {
        return None;
    }
    let tab = session.community.journal?;
    let world = &session.mission.world;
    let entries = tab.entries(world).collect::<Vec<_>>();
    let selected = session.community.index.min(entries.len().saturating_sub(1));
    let name = |q| language.journal_name(world, q);
    Some(JournalSheet {
        tabs: [
            language.text("진행 중인 임무", "ACTIVE MISSIONS"),
            language.text("완료한 임무", "COMPLETED MISSIONS"),
            language.text("실패한 임무", "FAILED MISSIONS"),
        ],
        active: tab as usize,
        names: entries.iter().map(name).collect(),
        selected,
        notes: entries
            .get(selected)
            .map(|q| language.journal_notes(session, tab, q))
            .unwrap_or_default(),
        empty: empty_text(tab, language),
    })
}

impl View {
    pub(super) fn mission_journal(
        &self,
        session: &Session,
        tab: MissionTab,
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let world = &session.mission.world;
        let entries = tab.entries(world).collect::<Vec<_>>();
        let index = session.community.index.min(entries.len().saturating_sub(1));
        let names: Vec<_> = entries
            .iter()
            .map(|q| self.language.journal_name(world, q))
            .collect();
        let notes = entries
            .get(index)
            .map(|q| self.language.journal_notes(session, tab, q))
            .unwrap_or_default();
        self.journal_page(tab, index, &names, &notes, cols, rows)
    }

    fn journal_page(
        &self,
        tab: MissionTab,
        index: usize,
        names: &[String],
        notes: &[String],
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        use MissionTab::*;
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let tabs = [
            (Active, tr("진행 중", "Active")),
            (Completed, tr("완료", "Completed")),
            (Failed, tr("실패", "Failed")),
        ]
        .map(|(current, label)| {
            if current == tab {
                format!("[{label}]")
            } else {
                label.to_owned()
            }
        })
        .join("   ");
        let tabs = if names.is_empty() {
            tabs
        } else {
            format!("{tabs}   {}/{}", index + 1, names.len())
        };
        let rule = self.paint(DIM, line(&"─".repeat(width)));
        let mut lines = vec![
            self.paint(RUST, line(tr("임무", "MISSIONS"))),
            self.paint(PALE, line(&tabs)),
            rule.clone(),
        ];
        // The frame already used three rows. Reserve the last one for navigation.
        let room = usize::from(rows).saturating_sub(4 + lines.len());
        if names.is_empty() {
            lines.push(line(empty_text(tab, self.language)));
        } else {
            let wide = width >= 68;
            let list_width = if wide { 28 } else { width };
            let detail_width = if wide { width - list_width - 3 } else { width };
            let mut details = Vec::new();
            wrap_dialogue(&names[index], detail_width, &mut details);
            let heading = details.len();
            for note in notes {
                wrap_dialogue(note, detail_width, &mut details);
            }
            // Keep the page boundary fixed as the selected description changes.
            let page = if wide { room } else { room / 3 }.max(1);
            let first = index / page * page;
            let end = names.len().min(first + page);
            let left = |i: usize| {
                // Screen::row_delta recognizes this numeric prefix for mouse selection.
                let marker = if i == index { '>' } else { ' ' };
                let label = fit_name(&format!("{marker} {} {}", i + 1, names[i]), list_width);
                let padding = if wide {
                    list_width.saturating_sub(label.width())
                } else {
                    0
                };
                self.paint(
                    if i == index { AMBER } else { PALE },
                    format!("  {label}{}", " ".repeat(padding)),
                )
            };
            let available = if wide {
                room
            } else {
                room.saturating_sub(end - first + 1)
            };
            if details.len() > available {
                details.truncate(available);
                if let Some(last) = details.last_mut() {
                    last.push('…');
                }
            }
            let right = |i: usize| {
                let text = details.get(i).map_or("", String::as_str);
                self.paint(
                    if i < heading { MINT } else { PALE },
                    fit_name(text, detail_width),
                )
            };
            if wide {
                for row in 0..(end - first).max(details.len()) {
                    let name = if first + row < end {
                        left(first + row)
                    } else {
                        " ".repeat(list_width + 2)
                    };
                    lines.push(format!("{name}{}{}", self.paint(DIM, " │ "), right(row)));
                }
            } else {
                lines.extend((first..end).map(left));
                lines.push(rule);
                lines.extend((0..details.len()).map(|i| format!("  {}", right(i))));
            }
        }
        lines.push(self.paint(
            AMBER,
            line(tr(
                "[ ] 탭   j/k 선택   Esc 뒤로",
                "[ ] tabs   j/k select   Esc back",
            )),
        ));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Step across list pages with a long Korean name and a multi-line clue.
    /// Both layouts must keep exactly one selectable row, the clue and the keys.
    #[test]
    fn mission_pages_keep_the_selection_and_keys_visible() {
        let names: Vec<_> = (1..=41)
            .map(|i| format!("임무 {i}  {}", "생존자 구조 ".repeat(6)))
            .collect();
        let notes = [
            "목표 (169,267) Z+0".to_owned(),
            "문 너머의 단서를 찾으세요. ".repeat(50),
        ];
        for (cols, rows) in [(56, 21), (80, 24)] {
            for language in [Language::Ko, Language::En] {
                let view = View {
                    language,
                    color: false,
                };
                for index in 0..names.len() {
                    let page =
                        view.journal_page(MissionTab::Active, index, &names, &notes, cols, rows);
                    assert!(page.len() <= usize::from(rows - 3));
                    assert!(page.iter().all(|line| line.width() <= usize::from(cols)));
                    let mut selected = page.iter().filter(|line| line.starts_with("  > "));
                    assert!(selected
                        .next()
                        .unwrap()
                        .starts_with(&format!("  > {} ", index + 1)));
                    assert!(selected.next().is_none());
                    assert!(page.iter().any(|line| line.contains("(169,267) Z+0")));
                    assert!(page.last().unwrap().contains("Esc"));
                }
            }
        }
    }

    /// With no accepted missions, all three tabs explain their own empty
    /// state without showing a nearby survivor or an actionable list row.
    #[test]
    fn empty_mission_tabs_have_distinct_messages() {
        let view = View {
            language: Language::En,
            color: false,
        };
        for (tab, text) in [
            (MissionTab::Active, "no active missions"),
            (MissionTab::Completed, "haven't completed"),
            (MissionTab::Failed, "haven't failed"),
        ] {
            let page = view.journal_page(tab, 0, &[], &[], 56, 21);
            assert_eq!(page[0].trim(), "MISSIONS");
            assert!(page.iter().any(|line| line.contains(text)));
            assert!(page.iter().all(|line| !line.starts_with("  > ")));
        }
    }
}
