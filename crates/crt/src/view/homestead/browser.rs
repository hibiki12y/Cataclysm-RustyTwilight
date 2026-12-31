//! Construction rows are numbered just like other keyboard lists so a
//! pointer can select one without paying for work or changing a tile.

use super::super::requirement_text::{plain, TextLine};
use super::*;
use crt_core::{Catalog, Named};

impl Language {
    pub(crate) fn construction_term<'a>(
        self,
        data: &'a Catalog,
        kind: Named,
        id: &'a str,
    ) -> &'a str {
        self.named(data, kind, id)
    }

    pub(crate) fn construction_result(self, obj: &crt_core::Definition) -> &str {
        self.terrain_or_furniture_name(obj)
    }

    fn construction_problem(self, session: &Session, stage: BuildRow) -> &'static str {
        let menu = &session.homestead;
        if menu.placing() && menu.blocked {
            return self.text(
                "이 방향에는 건설할 수 없습니다.",
                "Cannot build in that direction.",
            );
        }
        let game = &session.mission;
        let world = &game.world;
        let reason = menu
            .square(game)
            .filter(|&p| world.can_see(p))
            .and_then(|p| {
                world
                    .construction_preview(p, stage.id(), &game.training()?.skills, game.recipes()?)
                    .err()
            });
        reason.map_or_else(
            || {
                self.text(
                    "건설 가능한 인접 칸이 없습니다.",
                    "No suitable nearby square.",
                )
            },
            |err| self.build_problem(&err.to_string()),
        )
    }

    fn construction_duration(self, world: &crt_core::World, stage: BuildRow) -> String {
        let moves = world.construction_time(match stage {
            BuildRow::Build(plan) => plan.duration_moves,
            BuildRow::Takedown(plan) => plan.duration_moves,
        });
        let second = crt_core::MOVES_PER_TURN;
        if moves % second != 0 {
            return format!("{}{}", seconds(u64::from(moves)), self.text("초", "s"));
        }
        let secs = moves / second;
        let mut time = super::super::needs::format_duration(self, secs);
        if secs >= 60 && secs % 60 != 0 {
            time.push(' ');
            time.push_str(&super::super::needs::format_duration(self, secs % 60));
        }
        time
    }

    fn construction_tab(self, tab: &str) -> &'static str {
        let tr = |ko, en| self.text(ko, en);
        match tab {
            "FAVORITE" => tr("즐겨찾기", "Favorite"),
            "ALL" => tr("전부", "All"),
            "CONSTRUCT" => tr("건설", "Constructions"),
            "WORKSHOP" => tr("작업장", "Workshop"),
            "FURN" => tr("가구", "Furniture"),
            "DIG" => tr("채굴", "Digging and Mining"),
            "REPAIR" => tr("수리", "Repairing"),
            "REINFORCE" => tr("보강", "Reinforcing"),
            "DECORATE" => tr("장식", "Decorative"),
            "FARM_WOOD" => tr("경작/벌목", "Farming and Woodcutting"),
            "WINDOWS" => tr("창문", "Windows"),
            "RECREATION" => tr("오락용 가구", "Recreational Furniture"),
            "FILTER" => tr("검색 결과", "Filter"),
            _ => tr("기타", "Others"),
        }
    }
}

impl View {
    pub(super) fn construction_panel(
        &self,
        session: &Session,
        cols: u16,
        rows: u16,
    ) -> Vec<String> {
        let menu = &session.homestead;
        let game = &session.mission;
        let world = &game.world;
        let data = world.map().catalog();
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let projects = menu.projects(session);
        let tab = lang.construction_tab(menu.construction_tab());
        let visibility = if menu.ready_only() {
            tr("가능한 작업만", "Available only")
        } else {
            ""
        };
        let mut lines = vec![self.paint(
            RUST,
            line(&format!(
                "{}   ‹ {tab} ›   {}   {visibility}",
                tr("건설", "CONSTRUCTION"),
                projects.len()
            )),
        )];
        if menu.editing || !menu.filter.is_empty() {
            let tail = super::super::fit_tail(&menu.filter, width.saturating_sub(12));
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{}  {tail}{}",
                    tr("필터", "Filter"),
                    if menu.editing { "_" } else { "" }
                )),
            ));
        }
        if menu.editing {
            lines.push(line(tr(
                "c 재료   t 도구   Q 기능   p 주 기술   s 기술   d 설명",
                "c component  t tool  Q quality  p primary skill  s skill  d description",
            )));
            lines.push(line(tr(
                "예) c:2x4,Q:HAMMER   Enter 적용   Esc 취소",
                "e.g. c:2x4,Q:HAMMER   Enter apply   Esc cancel",
            )));
        }
        if let Some(job) = world.current_build() {
            lines.push(self.paint(
                AMBER,
                line(&format!(
                    "{}   {}",
                    lang.named(data, Named::Construction, &job.blueprint),
                    tr("> 계속   - 포기", "> resume   - abandon")
                )),
            ));
        }
        let Some(selected) = projects.get(menu.index) else {
            lines.push(line(tr(
                "표시할 건설 작업이 없습니다.",
                "No matching constructions.",
            )));
            lines.push(line(tr(
                "← → 분류   / 검색   r 초기화   ; 불가 표시 전환",
                "← → tabs   / filter   r reset   ; toggle unavailable",
            )));
            return lines;
        };
        let title = |id| lang.named(data, Named::Construction, id);
        let sites: Vec<_> = lang
            .direction_commands()
            .into_iter()
            .filter_map(|(dir, _)| selected.at(game, dir).map(|plan| (dir, plan)))
            .collect();
        if menu.placing() {
            lines.push(self.paint(AMBER, line(title(selected.group()))));
            lines.push(line(tr(
                "어디에 건설하시겠습니까?   Esc 목록",
                "Where to build?   Esc back to list",
            )));
            for &(dir, _) in &sites {
                let target = world.player().neighbor(dir).expect("previewed site");
                lines.push(line(&format!(
                    "{}   {}   {}",
                    step_key(dir),
                    arrow(dir),
                    lang.site_name(game, target)
                )));
            }
            if menu.blocked {
                lines.push(self.paint(
                    DANGER,
                    line(tr(
                        "이 방향에는 건설할 수 없습니다.",
                        "Cannot build in that direction.",
                    )),
                ));
            }
            return lines;
        }
        let capacity = usize::from(rows.saturating_sub(13))
            .saturating_sub(lines.len())
            .clamp(3, 12);
        let start = menu
            .index
            .saturating_sub(capacity / 2)
            .min(projects.len().saturating_sub(capacity));
        for (i, row) in projects.iter().enumerate().skip(start).take(capacity) {
            let pointer = if i == menu.index { ">" } else { " " };
            let favorite = if session
                .scenario_controls
                .favorite_builds
                .contains(row.group())
            {
                "★ "
            } else {
                ""
            };
            let row = line(&format!(
                "{pointer} {:>3}  {favorite}{}",
                i + 1,
                title(row.group())
            ));
            lines.push(if i == menu.index {
                self.paint(AMBER, row)
            } else {
                row
            });
        }
        let stage = selected.stages()[menu.detail];
        lines.push(self.paint(
            WATER,
            line(&format!(
                "{} {}/{}    {}    {}",
                tr("단계", "Stage"),
                menu.detail + 1,
                selected.stages().len(),
                lang.construction_duration(world, stage),
                title(selected.group())
            )),
        ));
        if sites.is_empty() || menu.blocked {
            lines.push(self.paint(DANGER, line(lang.construction_problem(session, stage))));
        } else {
            let dirs: String = sites.iter().map(|&(dir, _)| arrow(dir)).collect();
            lines.push(self.paint(
                MINT,
                line(&format!("{}   {dirs}", tr("건설 가능", "Ready to build"))),
            ));
        }
        if let Some(req) = game
            .recipes()
            .and_then(|r| r.resolve(stage.requirements()).ok())
        {
            let details = lang.requirement_rows(data, &req, stage.skills(), 1);
            let room = usize::from(rows.saturating_sub(6)).saturating_sub(lines.len());
            lines.extend(details.iter().take(room).map(|d| line(d)));
        }
        if !menu.editing {
            lines.push(line(tr(
                "↑↓ 선택   ←→ 분류   PgUp/PgDn 단계   Enter 방향",
                "↑↓ select   ←→ tabs   PgUp/PgDn stage   Enter place",
            )));
            lines.push(line(tr(
                "/ 검색   r 초기화   * 즐겨찾기   ; 불가 표시 전환",
                "/ filter   r reset   * favorite   ; toggle unavailable",
            )));
        }
        lines
    }
}

/// The web browser can lay the two panes out independently of a terminal
/// row width. Keep a bounded interval around the cursor, even for modded data.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct ConstructionSheet {
    tabs: Vec<ConstructionTab>,
    rows: Vec<ConstructionRow>,
    selected: usize,
    total: usize,
    ready_only: bool,
    placing: bool,
    filter: String,
    active_job: Option<String>,
    details: Option<ConstructionDetails>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct ConstructionTab {
    label: &'static str,
    active: bool,
    pick: crate::client::Command,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct ConstructionRow {
    index: usize,
    label: String,
    favorite: bool,
    pick: crate::client::Command,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct ConstructionDetails {
    name: String,
    stage: usize,
    stages: usize,
    category: &'static str,
    problem: Option<&'static str>,
    /// The speed at this place and its colour.
    pace: Option<(String, u8)>,
    /// Every stage, one below the other.
    requirements: Vec<TextLine>,
    /// The line where the chosen stage starts.
    detail: usize,
    directions: Vec<ConstructionSite>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct ConstructionSite {
    key: char,
    arrow: char,
    label: &'static str,
    target: String,
}

impl View {
    pub(crate) fn construction_sheet(&self, session: &Session) -> Option<Box<ConstructionSheet>> {
        use crate::{client::Command, controls::homestead::browser::TABS};
        let menu = &session.homestead;
        if !menu.browsing() {
            return None;
        }
        let lang = self.language;
        let game = &session.mission;
        let world = &game.world;
        let data = world.map().catalog();
        let tab = menu.construction_tab();
        let projects = menu.projects(session);
        let tabs = TABS
            .iter()
            .map(|&id| ConstructionTab {
                label: lang.construction_tab(id),
                active: tab == id,
                pick: Command::Action {
                    id: format!("construction/tab/{id}"),
                },
            })
            .collect();
        let first = menu
            .index
            .saturating_sub(25)
            .min(projects.len().saturating_sub(51));
        let name = |id| lang.named(data, Named::Construction, id).to_owned();
        let rows = projects
            .iter()
            .enumerate()
            .skip(first)
            .take(51)
            .map(|(index, project)| {
                let group = project.group();
                ConstructionRow {
                    index,
                    label: name(group),
                    favorite: session.scenario_controls.favorite_builds.contains(group),
                    pick: Command::Action {
                        id: format!("construction/project/{group}"),
                    },
                }
            })
            .collect();
        let details = projects.get(menu.index).map(|project| {
            let plan = project.stages()[menu.detail];
            let directions: Vec<_> = lang
                .direction_commands()
                .into_iter()
                .filter_map(|(dir, label)| {
                    project.at(game, dir)?;
                    let target = world.player().neighbor(dir)?;
                    Some(ConstructionSite {
                        key: step_key(dir),
                        arrow: arrow(dir),
                        label,
                        target: lang.site_name(game, target),
                    })
                })
                .collect();
            let problem = (directions.is_empty() || menu.blocked)
                .then(|| lang.construction_problem(session, plan));
            let mut requirements: Vec<TextLine> = vec![lang.construction_origin_line()];
            let mut detail = 0;
            for (i, &stage) in project.stages().iter().enumerate() {
                if i > 0 {
                    requirements.push(plain(" "));
                }
                if i == menu.detail {
                    detail = requirements.len();
                }
                requirements.extend(lang.stage_text(game, i + 1, stage));
                if let BuildRow::Build(build) = stage {
                    let conditions = lang.condition_rows(game, build, true);
                    requirements.extend(conditions.iter().map(|row| plain(row)));
                }
            }
            requirements.truncate(256);
            ConstructionDetails {
                name: name(project.group()),
                stage: menu.detail + 1,
                stages: project.stages().len(),
                category: lang.construction_tab(plan.category()),
                problem,
                pace: project
                    .stages()
                    .first()
                    .and_then(|&stage| lang.build_pace(game, stage)),
                requirements,
                detail,
                directions,
            }
        });
        Some(Box::new(ConstructionSheet {
            tabs,
            rows,
            selected: menu.index,
            total: projects.len(),
            ready_only: menu.ready_only(),
            placing: menu.placing(),
            filter: menu.filter.clone(),
            active_job: world.current_build().map(|job| name(&job.blueprint)),
            details,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{
        tests::{shelter, Table},
        Command, Input,
    };

    /// What: construction detail sheets emit `Origin: 'Bright Nights'`,
    /// `Bash str` ranges, and `Speed modifiers: none` matching BN (#527).
    /// Why: `stage_text` omitted bash strength, speed modifiers, and origin.
    /// How: open Construction in the shelter, filter for `Build Brick Wall`,
    /// and inspect the serialized detail requirement lines.
    #[test]
    fn construction_details_show_origin_bash_str_and_speed_modifiers() {
        let mut game = shelter();
        let mut desk = Table::new(&game);
        desk.done(
            Command::Action {
                id: "construct".into(),
            },
            &mut game,
        );
        desk.press(Input::Char('/'), &mut game);
        desk.done(
            Command::Text {
                text: "Build Brick Wall".into(),
            },
            &mut game,
        );
        desk.press(Input::Enter, &mut game);
        let sheet = View {
            language: Language::En,
            color: false,
        }
        .construction_sheet(&game)
        .expect("construction sheet");
        let lines: Vec<String> = sheet
            .details
            .expect("details")
            .requirements
            .into_iter()
            .map(|segs| segs.into_iter().map(|(text, _)| text).collect::<String>())
            .collect();
        assert!(
            lines.iter().any(|l| l == "Origin: 'Bright Nights'"),
            "{lines:?}"
        );
        assert!(lines.iter().any(|l| l == "Bash str: 60 - 160"), "{lines:?}");
        assert!(lines.iter().any(|l| l == "Bash str: 30 - 100"), "{lines:?}");
        assert!(
            lines.iter().any(|l| l == "Speed modifiers: none"),
            "{lines:?}"
        );
    }
}
