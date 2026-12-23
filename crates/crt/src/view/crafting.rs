//! The recipe list and input handler share their selection. Only the
//! selected recipe runs the full physical preview, including liquid storage.

use crt_core::crafting::{Component, Recipe, Requirements};
use std::collections::BTreeMap;
use unicode_width::UnicodeWidthStr;

use super::{
    fit_name, seconds, Language, Place, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER,
};
use crate::controls::Session;
use crate::mission::Mission;

impl Language {
    fn product<'a>(self, mission: &'a Mission, recipe: &'a Recipe) -> &'a str {
        let data = mission.world.map().catalog();
        let name = data
            .item_definition(&recipe.result)
            .map_or(recipe.result.as_str(), |def| def.name.as_str());
        match recipe.result.as_str() {
            "water_clean" => self.text("깨끗한 물", name),
            "pointy_stick" => self.text("뾰족한 막대기", name),
            "bandages" => self.text("붕대", name),
            "rag" => self.text("헝겊", name),
            _ => name,
        }
    }

    fn craft_problem(self, reason: &str) -> &'static str {
        match reason {
            "not enough liquid storage" => self.text(
                "액체를 담을 용기가 부족합니다.",
                "Need more liquid storage.",
            ),
            "cannot carry liquid product" => self.text(
                "완성된 액체의 무게나 부피를 감당할 수 없습니다.",
                "Cannot carry the finished liquid.",
            ),
            "liquid product requires two hands" => self.text(
                "액체를 다루려면 두 손을 쓸 수 있어야 합니다.",
                "The finished liquid requires two free hands.",
            ),
            "return to the crafting site" => self.text(
                "작업을 시작한 칸으로 돌아가세요.",
                "Return to the crafting site.",
            ),
            "missing accessible materials, charged tools or required qualities" => self.text(
                "주변에 필요한 재료·도구·전력이 부족합니다.",
                "Missing materials, tool qualities or charges.",
            ),
            "no place for products" => self.text(
                "완성품을 놓을 자리가 없습니다.",
                "No room for the products.",
            ),
            _ => self.text(
                "이 수량으로 제작할 수 없습니다.",
                "Cannot craft this batch.",
            ),
        }
    }

    fn input_amount(self, component: &Component, batch: u16, tool: bool) -> String {
        let count = component.count;
        if count < 0 {
            return format!("×{}", count.unsigned_abs());
        }
        let total = i64::from(count) * i64::from(batch);
        if tool {
            format!("{total} {}", self.text("충전량", "charges"))
        } else {
            format!("×{total}")
        }
    }

    /// Each group must be met. Entries with the same group number are
    /// alternatives, so even long lists of substitute heat sources can be read.
    pub(super) fn requirement_rows(
        self,
        req: &Requirements,
        skills: &BTreeMap<String, u8>,
        batch: u16,
    ) -> Vec<String> {
        let mut rows = Vec::new();
        for (id, level) in skills {
            rows.push(format!(
                "{}   {} {level}",
                self.text("기술", "Skill"),
                self.skill(id)
            ));
        }
        let group = |label: &str, i: usize, j: usize, len: usize| {
            if len == 1 {
                format!("{label} {}", i + 1)
            } else {
                format!("{label} {}  ({}/{len})", i + 1, j + 1)
            }
        };
        for (label, groups, tool) in [
            (self.text("재료", "Part"), &req.components, false),
            (self.text("도구", "Tool"), &req.tools, true),
        ] {
            for (i, choices) in groups.iter().enumerate() {
                for (j, entry) in choices.iter().enumerate() {
                    let name = group(label, i, j, choices.len());
                    let amount = self.input_amount(entry, batch, tool);
                    rows.push(format!("{name}  {amount}   {}", entry.id));
                }
            }
        }
        for (i, choices) in req.qualities.iter().enumerate() {
            for (j, entry) in choices.iter().enumerate() {
                let name = group(self.text("기능", "Quality"), i, j, choices.len());
                rows.push(format!(
                    "{name}  ×{}   {} {}",
                    entry.amount, entry.id, entry.level
                ));
            }
        }
        rows
    }
}

impl View {
    pub(super) fn craft_feedback(&self, game: &Mission, place: impl Into<Place>) -> Option<String> {
        let place = place.into();
        let width = place.width();
        let tr = |ko, en| self.language.text(ko, en);
        if let Some(work) = game.work_report() {
            use crt_core::crafting::ItemWork;
            if let Some(n) = work.remaining {
                let key = match work.action {
                    ItemWork::Repair => "M",
                    ItemWork::Maintain(_) => "L .",
                    _ => "Z",
                };
                let hint = format!("{key} {}", tr("계속", "resume"));
                let next = match place {
                    Place::Screen(_) => hint.as_str(),
                    Place::Log => tr("남음", "left"),
                };
                return Some(fit_name(
                    &format!(
                        "{} #{}  {}s  {next}",
                        tr("작업 중단", "Paused"),
                        work.item,
                        seconds(u64::from(n)),
                    ),
                    width,
                ));
            }
            let label = if !work.completed {
                tr("작업 중단", "Interrupted")
            } else {
                match work.action {
                    ItemWork::Maintain(method) => self.language.maintenance_label(method, true),
                    ItemWork::Study => tr("독서", "Read"),
                    ItemWork::Dismantle => tr("분해", "Dismantled"),
                    ItemWork::Repair => {
                        use crt_core::crafting::RepairOutcome::*;
                        match work.repair.as_ref().map(|r| r.outcome) {
                            Some(Refitted) => tr("치수 맞춤 완료", "Refitted"),
                            Some(Downsized) => tr("작은 체형에 맞게 줄임", "Downsized"),
                            Some(Upsized) => tr("일반 치수로 늘림", "Upsized"),
                            Some(Reinforced) => tr("보강 완료", "Reinforced"),
                            Some(Unchanged)
                                if work
                                    .repair
                                    .as_ref()
                                    .is_some_and(|m| m.chance.tailoring.is_some()) =>
                            {
                                tr("의복 변화 없음", "Garment unchanged")
                            }
                            Some(Unchanged) => tr("수리 변화 없음", "No repair progress"),
                            Some(Damaged) => tr("수리 중 손상", "Damaged during repair"),
                            Some(Destroyed) => tr("수리 중 파손", "Destroyed during repair"),
                            _ => tr("수리", "Repaired"),
                        }
                    }
                }
            };
            let extra = match work.action {
                ItemWork::Study => format!(
                    "+{} XP  +{} {}",
                    work.practice,
                    work.learned.len(),
                    tr("제작법", "recipes")
                ),
                ItemWork::Maintain(_) => String::new(),
                ItemWork::Repair => format!("+{} XP", work.practice),
                ItemWork::Dismantle => {
                    let mut result =
                        format!("{} {}", work.produced.len(), tr("개 회수", "recovered"));
                    if let Some(r) = &work.recovery {
                        let lost = r.lost_to_damage.saturating_add(r.lost_to_skill);
                        if lost > 0 {
                            result.push_str(&format!(" {lost} {}", tr("개 손실", "lost")));
                        }
                    }
                    result
                }
            };
            return Some(fit_name(
                &format!(
                    "{label}  #{}  {}s  {extra}",
                    work.item,
                    seconds(u64::from(work.moves))
                ),
                width,
            ));
        }
        let report = game.craft_report()?;
        let recipe = game.recipes()?.get(&report.recipe)?;
        let product = self.language.product(game, recipe);
        if report.completed {
            let time = seconds(u64::from(report.moves));
            let label = tr("제작 완료", "Crafted");
            return Some(fit_name(&format!("{label}  {time}s  {product}"), width));
        }
        let job = game.world.current_craft()?;
        let left = seconds(u64::from(game.world.craft_remaining(job)));
        let text = match place {
            Place::Screen(_) => format!("{}  {left}s  {product}", tr("+> 계속", "+> resume")),
            Place::Log => format!(
                "{}  {product}  {left}s {}",
                tr("제작 중단", "Craft paused"),
                tr("남음", "left")
            ),
        };
        Some(fit_name(&text, width))
    }

    pub(super) fn crafting_panel(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        let game = &session.mission;
        let world = &game.world;
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let menu = &session.crafting;
        let recipes = menu.rows(game);
        let count = recipes.len();
        let active = world.current_craft();
        let batch = active.map_or(menu.batch, |job| job.batch);
        let selected = recipes.get(menu.index);
        let current = if selected.is_some() {
            menu.index + 1
        } else {
            0
        };
        let prompt = if let Some(job) = active {
            format!(
                "{} {},{}   {} {}s",
                tr("작업 위치", "Site"),
                job.origin.x,
                job.origin.y,
                tr("남은 작업", "Remaining"),
                seconds(u64::from(game.world.craft_remaining(job)))
            )
        } else {
            let prefix = tr("/ 검색  ", "/ Filter  ");
            let suffix = if menu.editing { "_" } else { "" };
            let room = width.saturating_sub(prefix.width() + suffix.len());
            let offset = menu.filter.len().saturating_sub(room);
            format!("{prefix}{}{suffix}", &menu.filter[offset..])
        };
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {current}/{count}   {} ×{batch}{}   {}",
                    tr("제작", "CRAFT"),
                    tr("수량", "Batch"),
                    if menu.entering_batch() { "_" } else { "" },
                    tr("일시 정지", "PAUSED")
                )),
            ),
            line(&prompt),
            rule.clone(),
        ];
        // Four list entries and three requirement rows fit in 56 x 21.
        let page = usize::from(rows.saturating_sub(17)).max(1);
        let start = menu.index / page * page;
        for index in start..start + page {
            if let Some(recipe) = recipes.get(index) {
                let name = self.language.product(game, recipe);
                let (pointer, color) = if index == menu.index {
                    ('>', AMBER)
                } else {
                    (' ', PALE)
                };
                lines.push(self.paint(
                    color,
                    line(&format!(
                        "{pointer} {:>4}   {}   {name}",
                        index + 1,
                        recipe.id
                    )),
                ));
            } else if index == 0 {
                lines.push(line(tr(
                    "일치하는 제작법이 없습니다.",
                    "No matching recipes.",
                )));
            } else {
                lines.push(String::new());
            }
        }
        lines.push(rule.clone());
        if let Some(recipe) = selected {
            let data = world.map().catalog();
            let amount = recipe
                .output(data, batch)
                .map_or_else(|_| "?".into(), |n| n.to_string());
            let eta = recipe.batch_time(batch).map_or_else(
                |_| "?".into(),
                |moves| seconds(u64::from(world.craft_time(moves))),
            );
            let name = self.language.product(game, recipe);
            lines.push(self.paint(WATER, line(&format!("×{amount}   {eta}s   {name}"))));
            let skill = if let Some(id) = &recipe.skill_used {
                let level = game.training().map_or(0, |training| training.level(id));
                let mut text = format!(
                    "{} {level}   {} {}",
                    self.language.skill(id),
                    tr("난이도", "Difficulty"),
                    recipe.difficulty
                );
                let bonus = world.craft_bonus_dice(id);
                if bonus != 0 {
                    text.push_str(&format!("   {} {bonus:+}", tr("기술 주사위", "Skill dice")));
                }
                text
            } else {
                tr("필요 기술 없음", "No primary skill").into()
            };
            lines.push(line(&skill));
            let catalog = game.recipes().expect("crafting catalog");
            let availability = match world.craft_preview(catalog, &recipe.id, batch) {
                Ok(_) => self.paint(MINT, line(tr("제작 가능", "Ready to craft"))),
                Err(error) => self.paint(
                    DANGER,
                    line(self.language.craft_problem(&error.to_string())),
                ),
            };
            lines.push(availability);
            let details = self.language.requirement_rows(
                &recipe.requirements,
                &recipe.required_skills,
                batch,
            );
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
            for i in menu.detail..menu.detail + 3 {
                lines.push(details.get(i).map_or_else(String::new, |text| line(text)));
            }
        }
        lines.push(rule);
        if menu.editing {
            lines.push(line(tr(
                "BN ID·영문 이름 입력   Enter / . 검색",
                "BN id or name   Enter / . to filter",
            )));
            lines.push(line(tr(
                "Backspace 지우기   Esc 취소",
                "Backspace erase   Esc cancel",
            )));
        } else {
            lines.push(self.paint(
                AMBER,
                line(if active.is_some() {
                    tr(
                        "> 10분까지 계속   X 작업 포기",
                        "> Resume up to 10 min   X abandon",
                    )
                } else {
                    tr(
                        "J/K 선택   [ ] 수량   * 직접 입력   . 제작",
                        "J/K select  [ ] batch  * set batch  . craft",
                    )
                }),
            ));
            lines.push(line(tr(
                "+ / Esc 닫기   P 저장   R 재시작   Q 종료",
                "+ / Esc back   P save   R restart   Q quit",
            )));
        }
        lines
    }
}
