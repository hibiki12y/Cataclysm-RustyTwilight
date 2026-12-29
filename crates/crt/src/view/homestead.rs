//! Adjacent site work. Only the selected blueprint needs a physical
//! requirements preview, even on a map with hundreds of available plans.

pub(crate) mod browser;
mod takedown;
mod work;
pub(crate) use takedown::takedown_block_text;

use crt_core::{gates, Construction, CropStage, Direction, Point};
use unicode_width::UnicodeWidthStr;

use super::{
    fit_name, seconds, valley::arrow, weather::field_rows, Language, Place, View, AMBER, DANGER,
    DIM, MINT, RUST, WATER,
};
use crate::controls::{step_key, BuildNews, BuildRow, HomesteadInput, HomesteadReport, Session};
use crate::mission::Mission;

impl Language {
    fn work_name(self, input: HomesteadInput) -> &'static str {
        use HomesteadInput::*;
        match input {
            Inspect => self.text("살펴보기", "Inspect"),
            Build => self.text("건설", "Build"),
            Till => self.text("경작", "Till"),
            Sow => self.text("파종", "Sow"),
            Harvest => self.text("수확", "Harvest"),
            Fill => self.text("물 긷기", "Fill vessel"),
            Move => self.text("가구 이동", "Move furniture"),
            Bash => self.text("강타", "Bash"),
            Light => self.text("점화", "Light fire"),
            Douse => self.text("소화", "Douse fire"),
            Switch => self.text("전원 전환", "Switch appliance"),
            Wire => self.text("전력망 배선", "Grid wiring"),
            Card => self.text("연구소 출입증", "Science ID"),
            Security => self.text("보안 단말기", "Security terminal"),
            Gate => self.text("레버 조작", "Gate lever"),
            Fence => self.text("울타리 넘기", "Climb fence"),
            Descend => self.text("난간 내려가기", "Descend ledge"),
            Disarm => self.text("함정 해체", "Disarm trap"),
            Deploy => self.text("함정 설치", "Set trap"),
            Examine => self.text("모드 조사", "Examine (mod)"),
        }
    }

    fn crop_name(self, stage: CropStage) -> &'static str {
        match stage {
            CropStage::Seed => self.text("씨앗", "Seed"),
            CropStage::Seedling => self.text("새싹", "Seedling"),
            CropStage::Mature => self.text("성장", "Mature"),
            CropStage::Harvest => self.text("수확 가능", "Ready to harvest"),
        }
    }

    fn build_problem(self, reason: &str) -> &'static str {
        match reason {
            "insufficient construction skills" => self.text(
                "건설에 필요한 기술이 부족합니다.",
                "Insufficient construction skills.",
            ),
            "wrong construction starting tile"
            | "terrain flags do not match"
            | "construction requires a flat surface" => self.text(
                "이 지형이나 가구에는 건설할 수 없습니다.",
                "Unsuitable terrain or furniture.",
            ),
            "site occupied" | "expected an unoccupied adjacent tile" => {
                self.text("작업할 칸을 먼저 비우세요.", "Clear the work site first.")
            }
            "already built" => self.text("이미 설치되어 있습니다.", "Already built."),
            "construction requires diggable ground" => self.text(
                "파낼 수 있는 땅에만 지을 수 있습니다.",
                "Needs ground that can be dug.",
            ),
            "flammable construction site" => self.text(
                "불에 타는 바닥에는 지을 수 없습니다.",
                "The surface here can burn.",
            ),
            "denied construction flag" => self.text(
                "이 지형이나 가구에는 쓸 수 없는 공법입니다.",
                "This method does not suit the tile.",
            ),
            "visit the floor above first" => {
                self.text("먼저 위층에 가 보세요.", "Visit the floor above first.")
            }
            "visit the floor below first" => {
                self.text("먼저 아래층에 가 보세요.", "Visit the floor below first.")
            }
            "cannot build stairs past the map height limit"
            | "cannot build a ramp past the map height limit" => self.text(
                "층 높이 한계라 지을 수 없습니다.",
                "This is the height limit of the map.",
            ),
            "build the high end next to a low end of a ramp" => self.text(
                "경사로 낮은 쪽 옆에 지어야 합니다.",
                "Build it next to a low end of a ramp.",
            ),
            "construction needs at least two supports" => self.text(
                "양옆에 지지대가 둘 이상 필요합니다.",
                "Needs two supports beside the square.",
            ),
            "construction requires a roof overhead" => {
                self.text("지붕 아래에만 지을 수 있습니다.", "Needs a roof overhead.")
            }
            "construction site is blocked" => {
                self.text("작업할 칸을 먼저 비우세요.", "Clear the work site first.")
            }
            "trap on the construction site" => self.text(
                "작업할 칸에 함정이 있습니다.",
                "There is a trap on the site.",
            ),
            "too dark for construction" => self.text(
                "지금 건설하기에는 너무 어둡습니다.",
                "It is too dark to construct right now.",
            ),
            "unsupported construction" => self.text(
                "아직 지원하지 않는 건설입니다.",
                "This construction is not supported.",
            ),
            "unfinished construction here" => self.text(
                "짓다 만 시설이 있습니다. > 로 계속하세요.",
                "Unfinished work here. Press > to resume it.",
            ),
            "unreachable unfinished construction" => self.text(
                "짓다 만 시설에 손이 닿지 않습니다.",
                "The unfinished work is out of reach.",
            ),
            "unsupported unfinished construction" => self.text(
                "이어서 지을 수 없는 시설입니다. 철거만 됩니다.",
                "Cannot be finished yet. Only taking down works.",
            ),
            "dismount first" => self.text("먼저 내리세요.", "Dismount first."),
            "work would block the stairs" => self.text(
                "계단이 없어지는 작업은 할 수 없습니다.",
                "This would remove the stairs.",
            ),
            "work would block the entrance" => self.text(
                "입구가 막히는 작업은 할 수 없습니다.",
                "This would block the entrance.",
            ),
            "work would block the lower floor" => self.text(
                "아래층이 막히는 작업은 할 수 없습니다.",
                "This would block the lower floor.",
            ),
            "return to the same building site or cancel" => self.text(
                "건설 현장으로 돌아가거나 작업을 포기하세요.",
                "Return to the building site or abandon the job.",
            ),
            "missing accessible materials, charged tools or required qualities" => self.text(
                "주변에 필요한 재료·도구·전력이 부족합니다.",
                "Missing materials, tool qualities or charges.",
            ),
            _ => self.text("이곳에는 건설할 수 없습니다.", "Cannot build here."),
        }
    }

    fn build_news(self, news: BuildNews) -> &'static str {
        match news {
            BuildNews::LavaBelow => self.text(
                "바닥이 뜨거워 구덩이에서 멈췄습니다.",
                "Hot rock below. You stop at a pit.",
            ),
            BuildNews::BlockedAbove => self.text(
                "위가 뜨겁거나 축축해 파기를 멈췄습니다.",
                "Hot or damp rock overhead. You stop.",
            ),
            BuildNews::Curtains => self.text(
                "창을 막고 커튼과 봉을 거두었습니다.",
                "Window boarded. The curtains are yours.",
            ),
        }
    }

    /// Matches `HomesteadMenu::condition_count`.
    fn condition_rows(self, game: &Mission, plan: &Construction, browsing: bool) -> Vec<String> {
        if !game.world.in_wave(gates::ITEMS_DECONSTRUCTION_CONDITIONS) {
            return Vec::new();
        }
        let mut rows = Vec::new();
        if plan.rules.needs_diggable {
            rows.push(
                self.text("땅   파낼 수 있어야 함", "Ground   must be diggable")
                    .into(),
            );
        }
        if plan.rules.dark_craftable && !browsing {
            rows.push(self.text("빛   어두워도 가능", "Light   not needed").into());
        }
        let data = game.world.map().catalog();
        for (id, low, high) in data.byproduct_ranges(plan) {
            let amount = if low == high {
                low.to_string()
            } else {
                format!("{low}–{high}")
            };
            let item = self.item_name_by_id(data, &id);
            rows.push(format!(
                "{}   {item} {amount}",
                self.text("남는 것", "Leaves")
            ));
        }
        rows
    }

    fn site_name(self, game: &Mission, p: Point) -> String {
        let world = &game.world;
        if world.senses_enabled() && !world.can_see(p) {
            return self.text("보이지 않음", "Out of sight").into();
        }
        let Some(cell) = world.map().at(p) else {
            return String::new();
        };
        let mut name = self.terrain_or_furniture_name(cell.terrain).to_owned();
        if let Some(f) = cell.furniture {
            name.push_str("  ");
            name.push_str(self.terrain_or_furniture_name(f));
        }
        name
    }
}

impl Language {
    /// The news of work on an unfinished construction. None for other work.
    fn site_result(self, game: &Mission, report: &HomesteadReport) -> Option<String> {
        if let Some(back) = report.reclaimed {
            let mut text = match (back.lost, self.text("ko", "en")) {
                (0, "ko") => format!("철거했습니다. 재료 {}개를 발밑에 놓았습니다.", back.placed),
                (0, _) => format!("Taken down. {} items are at your feet.", back.placed),
                (lost, "ko") => {
                    format!("철거. 재료 {}개는 발밑, {lost}개는 자리 없음.", back.placed)
                }
                (lost, _) => format!(
                    "Taken down. {} at your feet, {lost} found no room.",
                    back.placed
                ),
            };
            if back.spilled > 0 {
                let n = back.spilled;
                text.push_str(&match self.text("ko", "en") {
                    "ko" => format!(" 쏟음 {n}개"),
                    _ => format!(" {n} spilled"),
                });
            }
            return Some(text);
        }
        if report.input != HomesteadInput::Build || report.completed {
            return None;
        }
        let site = game.world.build_site(report.target)?;
        let skills = &game.training()?.skills;
        if report.moves > 0 && !game.world.site_skills(report.target, skills) {
            return Some(
                self.text(
                    "기술이 부족해 더 지을 수 없습니다.",
                    "You lack the skill to go on.",
                )
                .into(),
            );
        }
        let player = game.world.player();
        let direction = Direction::ALL
            .into_iter()
            .find(|&d| player.neighbor(d) == Some(report.target))?;
        let left = site.left.map_or(0, u64::from);
        let plan_name = site.plan.map_or("", |id| {
            self.named(
                game.world.map().catalog(),
                crt_core::Named::Construction,
                id,
            )
        });
        Some(format!(
            "|{}> {}   {}s   {plan_name}",
            step_key(direction),
            self.text("건설 계속", "resume build"),
            seconds(left)
        ))
    }
}

impl View {
    /// What the panel says about the unfinished construction on the selected
    /// square: the header line with its commands.
    fn site_header(&self, session: &Session, at: Point) -> Option<String> {
        let world = &session.mission.world;
        let lang = self.language;
        let site = world.build_site(at)?;
        if session.homestead.confirm {
            // A trap under the site is tried on the way. BN does not say so;
            // only a trap that the survivor knows is named here. CRT has no
            // fall from a ledge.
            let trap = world
                .known_trap(at)
                .filter(|t| (t.difficulty > 0 || t.avoidance > 0) && t.action != "ledge");
            let (korean, english) = match trap.map(|t| t.action.as_str()) {
                Some("pit" | "pit_spikes" | "pit_glass" | "sinkhole") => (
                    "- 한 번 더: 철거 (구덩이에 떨어집니다)",
                    "- again: take down (you will fall in)",
                ),
                Some(_) => (
                    "- 한 번 더: 철거 (함정이 작동할 수 있습니다)",
                    "- again: take down (may set off the trap)",
                ),
                None => (
                    "- 한 번 더: 철거   다른 키: 유지",
                    "- again: take down   other key: keep",
                ),
            };
            return Some(lang.text(korean, english).into());
        }
        let ready = world.check_build_site(at).is_ok();
        let mut text = String::from(if ready {
            lang.text("> 계속   - 철거", "> resume   - take down")
        } else {
            lang.text("- 철거", "- take down")
        });
        text.push_str(&format!("   {}%", site.percent));
        if let Some(left) = site.left.filter(|_| ready) {
            text.push_str(&format!("   {}s", seconds(u64::from(left))));
        }
        Some(text)
    }

    /// Plan, materials and whether work can go on.
    fn site_lines(&self, game: &Mission, at: Point) -> Option<[(Option<u8>, String); 3]> {
        let world = &game.world;
        let lang = self.language;
        let site = world.build_site(at)?;
        let parts: Vec<_> = site
            .parts
            .iter()
            .map(|(id, n)| format!("{id} ×{n}"))
            .collect();
        let skills = &game.training()?.skills;
        let third = match world.check_build_site(at) {
            Err(error) => (Some(DANGER), lang.build_problem(&error.to_string()).into()),
            Ok(()) if !world.site_skills(at, skills) => (
                Some(AMBER),
                lang.build_problem("insufficient construction skills")
                    .into(),
            ),
            Ok(()) => (
                Some(MINT),
                lang.text("재료를 더 쓰지 않습니다.", "Needs no more materials.")
                    .into(),
            ),
        };
        Some([
            (
                Some(AMBER),
                format!(
                    "{}: {}",
                    lang.text("짓다 만 시설", "Unfinished"),
                    site.plan.unwrap_or("?")
                ),
            ),
            (
                None,
                format!(
                    "{}: {}",
                    lang.text("들어간 재료", "Materials inside"),
                    parts.join(", ")
                ),
            ),
            third,
        ])
    }

    pub(super) fn homestead_feedback(
        &self,
        game: &Mission,
        place: impl Into<Place>,
    ) -> Option<String> {
        let place = place.into();
        let width = place.width();
        let report = game.homestead_report()?;
        let lang = self.language;
        if report.input == HomesteadInput::Bash && game.world.struck().is_some() {
            // The log has a message for each of these sentences.
            let told = self.struck(game).into_iter().next();
            return told
                .filter(|_| place != Place::Log)
                .map(|(_, text)| fit_name(&text, width));
        }
        if let Some(text) = lang.site_result(game, report) {
            return Some(fit_name(&text, width));
        }
        if let Some(news) = report.news {
            return Some(fit_name(lang.build_news(news), width));
        }
        if let Some(note) = report.takedown {
            return Some(fit_name(&lang.takedown_result(note), width));
        }
        if place != Place::Log && report.input == HomesteadInput::Build && !report.completed {
            if let Some(job) = game.world.current_build() {
                let prompt = if game.world.takedowns().any(|t| t.id == job.blueprint) {
                    lang.text("|> 해체 계속", "|> resume taking apart")
                } else {
                    lang.text("|> 건설 계속", "|> resume build")
                };
                return Some(fit_name(
                    &format!(
                        "{}   {}s   {}",
                        prompt,
                        seconds(u64::from(game.world.construction_remaining(job))),
                        job.blueprint
                    ),
                    width,
                ));
            }
        }
        if report.unsated {
            let text = lang.text(
                "불이 성에 차지 않습니다. 더 질러야 합니다.",
                "It isn't enough. You need to light more.",
            );
            return Some(fit_name(text, width));
        }
        if let Some(result) = report.winch {
            use crt_core::community::WinchResult::*;
            let text = match result {
                Opened => lang.text("차고 문이 열렸습니다.", "Garage door opened."),
                Closed => lang.text("차고 문이 닫혔습니다.", "Garage door closed."),
                Blocked => lang.text("차고 문이 걸렸습니다.", "Garage door blocked."),
                Interrupted => lang.text("윈치 조작이 중단됐습니다.", "Winch interrupted."),
            };
            return Some(fit_name(
                &format!("{text}   {}s", seconds(report.moves)),
                width,
            ));
        }
        let result = if report.completed {
            lang.text("완료", "Done")
        } else if report.input == HomesteadInput::Security {
            if game.world.firebreak_console(report.target)
                || game.world.armory_console(report.target)
            {
                lang.text("경보", "Alarm")
            } else {
                lang.text("작동 중단", "Shutdown")
            }
        } else if report.input == HomesteadInput::Fence {
            lang.text("미끄러짐", "Slipped")
        } else if report.input == HomesteadInput::Bash {
            lang.text("파괴 실패", "Still intact")
        } else {
            lang.text("중단", "Interrupted")
        };
        let p = report.target;
        let task = lang.work_name(report.input);
        let mut text = format!("{task}  {result}   {},{}", p.x, p.y);
        // A strike whose debris kills the survivor ends before its time passes.
        if report.moves > 0 {
            text.push_str(&format!("   {}s", seconds(report.moves)));
        }
        if report.harvested > 0 {
            text.push_str(&format!("   +{}", report.harvested));
        }
        if report.leftovers > 0 {
            text.push_str(&format!("   +{}", report.leftovers));
        }
        Some(fit_name(&text, width))
    }

    pub(super) fn homestead_panel(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        use HomesteadInput::*;
        let game = &session.mission;
        let world = &game.world;
        let menu = &session.homestead;
        if menu.browsing() {
            return self.construction_panel(session, cols, rows);
        }
        let lang = self.language;
        let tr = |ko, en| lang.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |text: &str| format!("  {}", fit_name(text, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let target = menu.square(game).expect("adjacent work site");
        let grid = world.grid_at(target).unwrap_or_default();
        // An unfinished construction on the selected neighbour, if that is
        // the square that the panel shows.
        let site = menu.site_square(game).filter(|&p| p == target);
        // The row for the fields of the square, and what lies there.
        let mut here = None;
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {}   {}",
                    tr("거점", "HOMESTEAD"),
                    lang.work_name(menu.input),
                    tr("일시 정지", "PAUSED")
                )),
            ),
            line(&format!(
                "{}  {},{}   {}",
                if menu.input == Wire || menu.underfoot {
                    '@'
                } else {
                    arrow(menu.target)
                },
                target.x,
                target.y,
                lang.site_name(game, target)
            )),
            self.paint(
                WATER,
                line(&format!(
                    "{} {}/{} kJ   ☀ {}W   {} {}W   {} {}",
                    tr("전력망", "Grid"),
                    grid.stored_kj,
                    grid.capacity_kj,
                    grid.solar_watts,
                    tr("풍력", "Wind"),
                    grid.wind_watts,
                    tr("충전기", "Ports"),
                    grid.chargers
                )),
            ),
            line(tr(
                "1–9 방향   I 살펴보기   B 건설   M 가구 이동",
                "1–9 site   I inspect   B build   M move furniture",
            )),
            line(tr(
                "T 경작  S 파종  H 수확  F 물  V 전원  X 강타",
                "T till  S sow  H harvest  F fill  V switch  X bash",
            )),
            if let Some(header) = menu
                .site_square(game)
                .and_then(|p| self.site_header(session, p))
            {
                self.paint(AMBER, line(&header))
            } else if let Some(job) = world.current_build() {
                let prompt = if job.zone == world.active_zone() && job.origin == world.player() {
                    tr("> 계속   - 포기", "> resume   - abandon")
                } else {
                    tr("복귀 후 계속   - 포기", "Return to site   - abandon")
                };
                self.paint(
                    AMBER,
                    line(&format!(
                        "{prompt}   {},{}   {}s",
                        job.origin.x,
                        job.origin.y,
                        seconds(u64::from(world.construction_remaining(job)))
                    )),
                )
            } else {
                rule.clone()
            },
        ];
        if Examine.available(game) {
            lines.push(line(tr(
                "; 모드 조사   1–9 방향 · 5 발밑 · . 실행",
                "; examine (mod)   1–9 · 5 underfoot · . go",
            )));
        }
        if menu.input == Wire {
            let directions = [
                tr("북쪽", "North"),
                tr("동쪽", "East"),
                tr("남쪽", "South"),
                tr("서쪽", "West"),
                tr("위", "Up"),
                tr("아래", "Down"),
            ];
            lines.push(self.paint(
                AMBER,
                line(&format!(
                    "J/K {}/6  {}   {}",
                    menu.index + 1,
                    directions[menu.index],
                    tr("현재 구역 기준", "From current tile")
                )),
            ));
            if let Some(plan) = world.wire_plan(menu.index) {
                let [x, y, z] = plan.from;
                let [a, b, c] = plan.to;
                lines.push(line(&format!("({x},{y},{z}) → ({a},{b},{c})")));
                let action = if plan.connected {
                    tr("배선 해제", "Disconnect")
                } else {
                    tr("배선 연결", "Connect")
                };
                lines.push(line(&format!(
                    "{action}   {} ×{}",
                    tr("케이블", "Cable"),
                    plan.units * 2
                )));
                if plan.units > 0 {
                    lines.push(line(&format!(
                        "{} {} / {} / {}",
                        tr("납땜 도구 소모", "Solder / ethanol / toolset"),
                        plan.units * 3,
                        plan.units * 30,
                        plan.units
                    )));
                }
                if let Some(cost) = plan.bionic_cost_j {
                    let meter = tr("내장 전압계", "Built-in voltmeter");
                    let low = if plan.meter {
                        ""
                    } else {
                        tr("  전력 부족", "  Low power")
                    };
                    lines.push(self.paint(
                        if plan.meter { WATER } else { DANGER },
                        line(&format!("{meter}  {cost} J{low}")),
                    ));
                } else if !plan.meter {
                    lines.push(self.paint(
                        DANGER,
                        line(tr("전압계를 소지하세요.", "Carry a voltmeter.")),
                    ));
                }
            } else {
                lines.push(line(tr(
                    "이 방향으로 연결할 수 없습니다.",
                    "No available grid in this direction.",
                )));
            }
        } else if menu.input == Build {
            let prefix = tr("/ 검색  ", "/ Filter  ");
            let suffix = if menu.editing { "_" } else { "" };
            let room = width.saturating_sub(prefix.width() + suffix.len());
            lines.push(line(&format!(
                "{prefix}{}{suffix}",
                super::fit_tail(&menu.filter, room)
            )));
            let plans = menu.rows(game);
            if let Some(BuildRow::Takedown(plan)) = plans.get(menu.index) {
                lines.extend(self.takedown_lines(session, plan, plans.len(), target, cols, rows));
            } else if let Some(BuildRow::Build(plan)) = plans.get(menu.index) {
                let data = world.map().catalog();
                let title = lang.named(data, crt_core::Named::Construction, &plan.id);
                let title = if title == plan.id {
                    lang.named(data, crt_core::Named::Construction, &plan.rules.group)
                } else {
                    title
                };
                lines.push(self.paint(
                    AMBER,
                    line(&format!("J/K {}/{}   {title}", menu.index + 1, plans.len())),
                ));
                // A handler of BN can do all the work of a construction.
                let result = plan
                    .post_furniture
                    .as_deref()
                    .and_then(|id| {
                        data.furniture(id)
                            .map(|f| lang.terrain_or_furniture_name(f))
                    })
                    .or_else(|| {
                        plan.post_terrain.as_deref().and_then(|id| {
                            data.terrain(id).map(|t| lang.terrain_or_furniture_name(t))
                        })
                    })
                    .unwrap_or_else(|| {
                        lang.named(data, crt_core::Named::Construction, &plan.rules.group)
                    });
                lines.push(line(&format!(
                    "{}s  →  {result}",
                    seconds(u64::from(world.construction_time(plan.duration_moves)))
                )));
                let recipes = game.recipes().expect("settlement recipes");
                let skills = &game.training().expect("construction skills").skills;
                let available = match world.construction_preview(target, &plan.id, skills, recipes)
                {
                    Ok(_) => self.paint(MINT, line(tr("건설 가능", "Ready to build"))),
                    Err(error) => self.paint(DANGER, line(lang.build_problem(&error.to_string()))),
                };
                lines.push(available);
                if let Ok(req) = recipes.resolve(&plan.requirements) {
                    let mut details = lang.requirement_rows(data, &req, &plan.skills, 1);
                    details.extend(lang.condition_rows(game, plan, false));
                    let first = if details.is_empty() {
                        0
                    } else {
                        menu.detail + 1
                    };
                    lines.push(self.paint(
                        WATER,
                        line(&format!(
                            "A/D {first}/{}   {}",
                            details.len(),
                            tr("각 묶음마다 한 가지 필요", "One option required per group")
                        )),
                    ));
                    for detail in details
                        .iter()
                        .skip(menu.detail)
                        .take(usize::from(rows.saturating_sub(18)))
                    {
                        lines.push(line(detail));
                    }
                }
            } else {
                let excluded = world.map().catalog().excluded_builds();
                let found = excluded
                    .filter(|_| !menu.filter.is_empty())
                    .find(|row| row.id.to_ascii_lowercase().contains(&menu.filter));
                lines.push(line(&match found {
                    Some(row) => crate::compat::excluded_text(&row.id, lang),
                    None => tr("일치하는 설계도가 없습니다.", "No matching blueprints.").into(),
                }));
            }
        } else if menu.input == Deploy {
            use crt_core::TrapBlock::*;
            let rows = menu.deployments(game);
            lines.push(line(tr(
                "1–9 설치 방향   5 @ 발밑   Y 해체",
                "1–9 direction   5 @ underfoot   Y disarm",
            )));
            if let Some(row) = rows.get(menu.index) {
                let data = world.map().catalog();
                let name = data.trap(row.trap).map_or(row.trap, |t| lang.trap_name(t));
                lines.push(self.paint(
                    AMBER,
                    line(&format!(
                        "J/K {}/{}   #{}  {}",
                        menu.index + 1,
                        rows.len(),
                        row.instance,
                        lang.item_name_by_id(data, row.item)
                    )),
                ));
                let variant = if row.buried {
                    tr("매설", "Buried")
                } else {
                    tr("지면", "Surface")
                };
                lines.push(line(&format!("{variant}   {name}")));
                if let Some(center) = row.center {
                    lines.push(line(&format!(
                        "{} {},{}   {} {}   {} +{}",
                        tr("중심", "Center"),
                        center.x,
                        center.y,
                        row.elapsed,
                        tr("이동력", "moves"),
                        tr("함정 연습", "Practice"),
                        row.practice
                    )));
                }
                let (color, message) = match row.blocked {
                    Some(LuaRequired) => (
                        DANGER,
                        tr(
                            "Lua 빌드에서 --lua-mods bn 승인 필요",
                            "Requires Lua build and --lua-mods bn",
                        ),
                    ),
                    Some(Unsupported) => (
                        DANGER,
                        tr(
                            "아직 작동을 지원하지 않는 장치입니다.",
                            "This device's trigger is not supported yet.",
                        ),
                    ),
                    Some(Underfoot) => (
                        DANGER,
                        tr(
                            "이 장치는 발밑에 놓을 수 없습니다.",
                            "Choose a tile away from your feet.",
                        ),
                    ),
                    Some(Underwater) => (
                        DANGER,
                        tr(
                            "물속에서는 설치할 수 없습니다.",
                            "Cannot set this device underwater.",
                        ),
                    ),
                    Some(Surface) => (
                        DANGER,
                        tr("평평한 지면을 선택하세요.", "Choose a level surface."),
                    ),
                    Some(Supports) => (
                        DANGER,
                        tr(
                            "서로 마주 보는 두 지지점이 필요합니다.",
                            "Needs solid tiles on opposite sides.",
                        ),
                    ),
                    Some(Terrain) => (
                        DANGER,
                        tr(
                            "필요한 지형이 주변에 없습니다.",
                            "Required terrain is missing nearby.",
                        ),
                    ),
                    Some(Occupied) => (
                        DANGER,
                        tr("이미 함정이 있습니다.", "A known trap occupies this site."),
                    ),
                    Some(NoRoom) => (
                        DANGER,
                        tr(
                            "장치를 펼칠 공간이 부족합니다.",
                            "Not enough room for the entire device.",
                        ),
                    ),
                    None => (
                        MINT,
                        tr(
                            "설치하면 선택한 도구 1개를 소모합니다.",
                            "Setting consumes one selected tool.",
                        ),
                    ),
                };
                lines.push(self.paint(color, line(message)));
                if data
                    .item_definition(row.item)
                    .and_then(|d| d.trap_tool.as_ref())
                    .is_some_and(|t| t.bury.is_some())
                {
                    lines.push(line(tr(
                        "매설 선택은 삽질 3 이상과 팔 수 있는 땅 필요",
                        "Burial needs DIG 3 and diggable ground.",
                    )));
                }
            } else {
                lines.push(line(tr(
                    "소지한 설치 도구가 없습니다.",
                    "No carried trap tools.",
                )));
            }
        } else if let Some(rows) = site
            .filter(|_| matches!(menu.input, Inspect | Disarm))
            .and_then(|p| self.site_lines(game, p))
        {
            lines.push(line("7 ↖   8 ↑   9 ↗"));
            lines.push(line("4 ←    @    6 →"));
            lines.push(line("1 ↙   2 ↓   3 ↘"));
            for (color, text) in rows {
                lines.push(match color {
                    Some(color) => self.paint(color, line(&text)),
                    None => line(&text),
                });
            }
        } else {
            if Wire.available(game) {
                lines.push(line(tr(
                    "W 전력망 배선   J/K 방향 선택",
                    "W grid wiring   J/K choose direction",
                )));
            }
            lines.push(line("7 ↖   8 ↑   9 ↗"));
            lines.push(line(
                if menu.input == Disarm && world.trap_deployment_enabled() {
                    tr("4 ←   5 @ 발밑   6 →", "4 ←   5 @ here   6 →")
                } else {
                    "4 ←    @    6 →"
                },
            ));
            lines.push(line("1 ↙   2 ↓   3 ↘"));
            if game.ranch_winch(target) && world.can_see(target) {
                let hint = match world.ranch_gate_open() {
                    Some(false) => tr("G 차고 윈치로 문 열기", "G winch the garage door open"),
                    Some(true) => tr("G 차고 윈치로 문 닫기", "G winch the garage door shut"),
                    None => tr("G 차고 윈치 점검", "G inspect garage winch"),
                };
                lines.push(self.paint(MINT, line(hint)));
            } else if game.levels_enabled() {
                lines.push(line(tr(
                    "G 레버   U 울타리 넘기   N 난간 내려가기",
                    "G lever   U climb fence   N descend ledge",
                )));
            }
            if world.weather().is_some() {
                lines.push(line(if world.trap_deployment_enabled() {
                    tr(
                        "L 점화  E 물로 끄기  O 함정 설치  Y 해체",
                        "L light fire E douse with water O set trap Y disarm",
                    )
                } else if world.traps_enabled() {
                    tr(
                        "L 점화   E 물로 끄기   Y 함정 해체",
                        "L light fire   E douse with water   Y disarm trap",
                    )
                } else {
                    tr("L 점화   E 물로 끄기", "L light fire   E douse with water")
                }));
                if world.can_see(target) && world.armory_console(target) {
                    lines.push(self.paint(
                        MINT,
                        line(tr(
                            "Z 무기고 잠금 해제 (보안 3)",
                            "Z unlock armory (security 3)",
                        )),
                    ));
                }
                if world.can_see(target) && world.firebreak_console(target) {
                    lines.push(self.paint(
                        MINT,
                        line(tr(
                            "Z 방화문 잠금 해제 (보안 5)",
                            "Z unlock fire doors (security 5)",
                        )),
                    ));
                }
                if game.levels_enabled()
                    && world.can_see(target)
                    && world
                        .map()
                        .at(target)
                        .is_some_and(|c| c.terrain.id == "t_card_science")
                {
                    lines.push(
                        self.paint(MINT, line(tr("C 연구소 출입증 사용", "C swipe science ID"))),
                    );
                }
                if world.can_see(target) {
                    let fields = world
                        .fields_at(target)
                        .map(|(kind, intensity)| format!("{} {intensity}", lang.field_name(kind)))
                        .collect::<Vec<_>>();
                    if !fields.is_empty() {
                        lines.push(String::new());
                        here = Some((lines.len() - 1, fields));
                    }
                }
            }
            if let Some(crop) = world.crop_at(target) {
                lines.push(self.paint(
                    MINT,
                    line(&format!("{}   {}", lang.crop_name(crop.stage), crop.seed)),
                ));
            }
            match menu.input {
                Fill if world.sprinkler_tank(target).is_some() => {
                    let (kind, amount) = world.sprinkler_tank(target).expect("tank");
                    let pooled = world.pooled_fluids();
                    lines.push(line(&format!(
                        "{}   {}  {amount}",
                        if pooled {
                            tr("배관 탱크", "Plumbed tank")
                        } else {
                            tr("분사기 탱크", "Sprinkler tank")
                        },
                        kind
                    )));
                    if let Some(held) = world.fluid_assigned_tank_liquid(target) {
                        let held_name = lang.item_name_by_id(world.map().catalog(), held);
                        lines.push(line(&format!(
                            "{}   {held_name}",
                            tr("지정 액체", "Assigned")
                        )));
                    }
                    let vessels = menu.vessels(game);
                    if let Some(it) = vessels.get(menu.index) {
                        let liquid = world.contents(it.id).expect("selected liquid");
                        lines.push(line(&format!(
                            "J/K {}/{}  #{}  {}  +{}",
                            menu.index + 1,
                            vessels.len(),
                            it.id,
                            lang.item_name_of(world, liquid.kind),
                            world.tank_transfer(target, it.id)
                        )));
                        if world.pour_would_contaminate(target, it.id) {
                            let (korean, english) = if menu.confirm {
                                (
                                    ". 한 번 더: 섞어 붓기   다른 키: 취소",
                                    ". again: mix it in   other key: keep",
                                )
                            } else {
                                (
                                    "경고: 섞이면 깨끗한 물이 오염됩니다.",
                                    "Warning: mixing spoils the clean water.",
                                )
                            };
                            lines.push(self.paint(AMBER, line(tr(korean, english))));
                        }
                    } else if pooled {
                        lines.push(line(tr(
                            "부을 액체가 없거나 탱크가 가득 찼습니다.",
                            "Nothing to pour in, or the tank is full.",
                        )));
                    } else {
                        lines.push(line(tr(
                            "맞는 물이나 산이 없거나 탱크가 가득 찼습니다.",
                            "No compatible water or acid, or tank full.",
                        )));
                    }
                }
                Fill => {
                    let vessels = menu.vessels(game);
                    match (world.source_liquid(target), vessels.get(menu.index)) {
                        (Some(kind), Some(it)) => {
                            let n = world.remaining_charges(it.id, kind);
                            lines.push(self.paint(
                                AMBER,
                                line(&format!(
                                    "J/K {}/{}  #{}  {}",
                                    menu.index + 1,
                                    vessels.len(),
                                    it.id,
                                    self.instance_name(game, *it)
                                )),
                            ));
                            let mut label = format!("+{n}  {}", lang.item_name_of(world, kind));
                            if world.water_sources_enabled() {
                                let time = seconds(u64::from(
                                    world.elapsed_cost(u32::from(n) * crt_core::MOVES_PER_TURN),
                                ));
                                label.push_str(&format!("  {time}s"));
                                if let Some(chance) = world.water_poison_chance(target) {
                                    label.push_str(&format!(
                                        "  {} 1/{chance}",
                                        tr("오염 확률", "Poison risk")
                                    ));
                                }
                            }
                            lines.push(line(&label));
                        }
                        (Some(_), None) => lines.push(line(tr(
                            "담을 수 있는 용기가 없습니다.",
                            "No compatible vessel with room.",
                        ))),
                        _ => lines.push(line(tr(
                            "이 칸에는 수원이 없습니다.",
                            "No liquid source here.",
                        ))),
                    }
                }
                Sow => {
                    let seeds = menu.seeds(game);
                    if let Some(it) = seeds.get(menu.index) {
                        let def = world.item_definition(it.kind).expect("seed definition");
                        let data = def.seed.as_ref().expect("seed data");
                        lines.push(self.paint(
                            AMBER,
                            line(&format!(
                                "J/K {}/{}   #{}  {}",
                                menu.index + 1,
                                seeds.len(),
                                it.id,
                                lang.item_name(def)
                            )),
                        ));
                        lines.push(line(&format!(
                            "30s   {}   →   {}",
                            data.required_flag, data.fruit
                        )));
                    } else {
                        lines.push(line(tr(
                            "사용할 씨앗을 소지하고 있지 않습니다.",
                            "No carried seeds.",
                        )));
                    }
                }
                Move => {
                    if let Some(dest) = menu.destination_square(game) {
                        lines.push(line(&format!(
                            "→  {},{}   {}",
                            dest.x,
                            dest.y,
                            lang.site_name(game, dest)
                        )));
                    } else {
                        lines.push(line(tr(
                            "1–9 옮길 빈칸 선택   I 원래 위치 다시 선택",
                            "1–9 choose an empty destination   I reset",
                        )));
                    }
                }
                Disarm => {
                    if let Some(trap) = world.known_trap(target).filter(|_| world.can_see(target)) {
                        lines.push(self.paint(
                            AMBER,
                            line(&format!(
                                "{}    {} {}    {} {}",
                                lang.trap_name(trap),
                                tr("난이도", "Difficulty"),
                                trap.difficulty,
                                tr("함정 기술", "Skill"),
                                world.skill("traps")
                            )),
                        ));
                        let (color, note) = if !world.can_disarm_trap(target) {
                            (
                                DANGER,
                                tr(
                                    "지형에 붙었거나 지금 해체할 수 없는 함정입니다.",
                                    "This trap cannot be removed here.",
                                ),
                            )
                        } else if trap.difficulty > 0 {
                            (
                                DANGER,
                                tr(
                                    "실패하면 함정이 발동할 수 있습니다.",
                                    "Failure may trigger the trap.",
                                ),
                            )
                        } else {
                            (
                                MINT,
                                tr(
                                    "해체하면 부품이 이 칸에 놓입니다.",
                                    "Recovered parts stay on this square.",
                                ),
                            )
                        };
                        lines.push(self.paint(color, line(note)));
                    } else {
                        lines.push(line(tr(
                            "발견한 함정이 없습니다. 이동 중 5로 수색하세요.",
                            "No known trap. Press 5 in move mode to search.",
                        )));
                    }
                }
                Descend => {
                    let warning = if let Some(height) = game.ledge_height(target) {
                        format!(
                            "{height}{}",
                            tr(
                                "층 낙하 위험! 부상을 입거나 사망할 수 있습니다.",
                                "-level drop! You may be injured or killed."
                            )
                        )
                    } else {
                        tr(
                            "내려갈 수 있는 난간이 아닙니다.",
                            "No reachable landing below this ledge.",
                        )
                        .into()
                    };
                    lines.push(self.paint(DANGER, line(&warning)));
                }
                Light if world.lights_by_job() => {
                    let advice = match world.fire_advice(target) {
                        Ok(note) => note.map_or_else(
                            || tr("선택한 칸에 불을 붙입니다.", "Light a fire there.").into(),
                            |w| lang.text(&w.ko, &w.en).to_owned(),
                        ),
                        Err(w) => lang.text(&w.ko, &w.en).to_owned(),
                    };
                    let rows = super::panels::wrap(&advice, width);
                    lines.extend(rows.iter().map(|row| line(row)));
                }
                _ => lines.push(line(match menu.input {
                    Inspect => world
                        .known_trap(target)
                        .filter(|_| world.can_see(target))
                        .map(|trap| lang.trap_name(trap))
                        .unwrap_or_else(|| {
                            tr(
                                "주변 한 칸을 선택하고 작업 키를 누르세요.",
                                "Select an adjacent site, then choose a task.",
                            )
                        }),
                    Till => tr(
                        "300s   경작할 수 있는 빈 흙이 필요합니다.",
                        "300s   Requires empty, plowable soil.",
                    ),
                    Harvest => tr(
                        "10s   다 자란 작물을 수확합니다.",
                        "10s   Gather a crop ready for harvest.",
                    ),
                    Switch => tr(
                        "설치된 전기 기기의 스위치를 전환합니다.",
                        "Flip the switch on an installed appliance.",
                    ),
                    Light => tr(
                        "선택한 칸의 땔감과 주변의 성냥이 필요합니다.",
                        "Needs firewood on site and a charged firestarter.",
                    ),
                    Gate if game.ranch_winch(target) && world.can_see(target) => tr(
                        "문이 닫힐 때 통로 안의 사람과 차량이 다칠 수 있습니다.",
                        "Closing can injure people and damage vehicles.",
                    ),
                    Gate => tr(
                        "옆의 레버로 연결된 문을 여닫습니다.",
                        "Operate the adjacent gate lever.",
                    ),
                    Fence => tr(
                        "곧장 철망을 넘습니다. 미끄러질 수 있습니다.",
                        "Climb straight across. You may slip.",
                    ),
                    Security => tr(
                        "보안 실패 시 경보 또는 단말기 고장",
                        "Failure triggers an alarm or shutdown.",
                    ),
                    Card => tr(
                        "출입증으로 문을 열고 포탑을 정지합니다.",
                        "Swipe an ID to unlock doors and disarm turrets.",
                    ),
                    Douse => tr(
                        "물 한 잔으로 불의 세기를 1 낮춥니다.",
                        "Use one serving of water to reduce fire by 1.",
                    ),
                    Bash => tr(
                        "한 번 강타합니다. 실패해도 시간이 흐릅니다.",
                        "One strike costs time even if it fails.",
                    ),
                    _ => unreachable!(),
                })),
            }
        }
        if menu.blocked && !matches!(menu.input, Build | Deploy) {
            lines.push(self.paint(
                DANGER,
                line(tr(
                    "이 칸에서는 작업할 수 없습니다.",
                    "Cannot perform this task here.",
                )),
            ));
        }
        lines.push(rule);
        if menu.editing {
            lines.push(line(tr(
                "설계도·지형·가구 ID 입력   Enter / . 검색",
                "Blueprint, terrain or furniture ID   Enter / .",
            )));
            lines.push(line(tr(
                "Backspace 지우기   Esc 취소",
                "Backspace erase   Esc cancel",
            )));
        } else {
            lines.push(self.paint(
                AMBER,
                line(tr(
                    "/ 설계도 검색   J/K 선택   . 실행",
                    "/ find blueprint   J/K select   . confirm",
                )),
            ));
            lines.push(line(tr(
                "| / Esc 닫기   P 저장   R 재시작   Q 종료",
                "| / Esc back   P save   R restart   Q quit",
            )));
        }
        // The names of the fields may take the rows that nothing else needs.
        if let Some((at, fields)) = here {
            let limit = usize::from(rows.saturating_sub(3)).saturating_sub(lines.len()) + 1;
            let fields = field_rows("", &fields, width, limit).into_iter();
            lines.splice(at..=at, fields.map(|row| self.paint(DANGER, line(&row))));
        }
        lines
    }
}
