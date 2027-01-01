//! The recipe list and input handler share their selection. Only the
//! selected recipe runs the full physical preview, including liquid storage.

pub(super) mod browser;

use crt_core::{
    crafting::{
        Component, CraftOutcome, CraftReport, CraftSpeed, CraftStop, Recipe, Requirements,
        WorkPlace,
    },
    Catalog, Named, World,
};
use std::collections::BTreeMap;
use unicode_width::UnicodeWidthStr;

use super::{
    fit_name, fit_tail, seconds, Language, Place, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER,
};
use crate::controls::Session;
use crate::mission::Mission;

impl Language {
    /// One line per group so the recipe editor can keep live results on a
    /// 56-column screen. The web client wraps the same groups on phones.
    fn recipe_filter_help(self) -> &'static [&'static str] {
        if self.korean() {
            &[
                "완성품 이름 검색   , 조건 추가   - 제외",
                "= > < >= <=   dt>15   s:재봉<6,Q:절단>=1",
                "c:재료   t:도구   b:부산물   d:완성품 설명",
                "Q:필요한 도구 기능   q:완성품의 기능",
                "s:관련 기술   p:주 기술",
                "m:예 배운 제작법   r:예 분해 가능   (예/아니요)",
                "피해   dt 합계   db 타격   dc 절단   dp 관통",
                "방어   pb 타격   pc 절단   pbl 총탄",
                "방어   pa 산성   pf 화염   pe 환경",
                "w 보온   st 수납 (L)   en 방해도",
            ]
        } else {
            &[
                "Search by result name   , combine   - exclude",
                "= > < >= <=   dt>15   s:tailoring<6,Q:cutting>=1",
                "c:component   t:tool   b:byproduct   d:description",
                "Q:required quality   q:result quality",
                "s:any skill   p:primary skill",
                "m:yes memorized   r:yes reversible   (yes/no)",
                "Damage   dt total   db bash   dc cut   dp pierce",
                "Protection   pb bash   pc cut   pbl ballistic",
                "Protection   pa acid   pf fire   pe environmental",
                "w warmth   st storage (L)   en encumbrance",
            ]
        }
    }

    fn product<'a>(self, mission: &'a Mission, recipe: &'a Recipe) -> &'a str {
        self.result_name(&mission.world, recipe)
    }

    /// The name of what a recipe makes.
    pub(crate) fn result_name<'a>(self, world: &'a World, recipe: &'a Recipe) -> &'a str {
        let data = world.map().catalog();
        if let Some(def) = data.item_definition(&recipe.result) {
            let translated = self.item_name(def);
            if translated != def.name {
                return translated;
            }
            return match recipe.result.as_str() {
                "water_clean" => self.text("깨끗한 물", translated),
                "pointy_stick" => self.text("뾰족한 막대기", translated),
                "bandages" => self.text("붕대", translated),
                "rag" => self.text("헝겊", translated),
                _ => translated,
            };
        }
        recipe.result.as_str()
    }

    pub(super) fn craft_problem(self, reason: &str) -> &'static str {
        match reason {
            "your eyes won't focus without reading glasses" => self.text(
                "원시용 안경이 없으면 초점을 맞출 수가 없습니다.",
                "Your eyes won't focus without reading glasses.",
            ),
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
            "too dark to craft" => self.text(
                "너무 어두워서 제작할 수 없습니다.",
                "Too dark to craft this.",
            ),
            "morale is too low to craft" => self.text(
                "의욕이 너무 낮아 제작할 수 없습니다.",
                "Your morale is too low to craft this.",
            ),
            "the work is too large for this place" => self.text(
                "너무 크거나 무거워 작업대나 적은 수량이 필요합니다.",
                "Too large here. Use a workbench or a smaller batch.",
            ),
            _ => self.text(
                "이 수량으로 제작할 수 없습니다.",
                "Cannot craft this batch.",
            ),
        }
    }

    pub(super) fn amounts<'a>(
        self,
        data: &Catalog,
        parts: impl IntoIterator<Item = (&'a String, u32)>,
    ) -> String {
        let parts: Vec<_> = parts
            .into_iter()
            .map(|(id, count)| format!("{} ×{count}", self.item_name_by_id(data, id)))
            .collect();
        parts.join(", ")
    }

    /// Only the causes that change the speed, as in the activity window of BN.
    fn speed_line(self, speed: &CraftSpeed) -> String {
        let percent = |n: f32| (n * 100.).round() as i32;
        let place = match speed.place {
            WorkPlace::Hands => self.text("맨손", "Hands"),
            WorkPlace::Ground => self.text("지면", "Ground"),
            WorkPlace::Bench => self.text("작업대", "Bench"),
        };
        let total = if speed.stop().is_some() {
            0
        } else {
            percent(speed.rate() as f32 / 10_000.)
        };
        let mut line = format!("{} {total}%", self.text("속도", "Speed"));
        for (label, value) in [
            (self.text("조명", "Light"), speed.light),
            (place, speed.bench),
            (self.text("의욕", "Morale"), speed.morale),
            (self.text("몸 상태", "Body"), speed.body),
            (self.text("특성", "Traits"), speed.traits),
        ] {
            if percent(value) != 100 {
                line.push_str(&format!("   {label} {}%", percent(value)));
            }
        }
        line
    }

    /// What went wrong, and why the work stopped.
    fn craft_outcome(self, data: &Catalog, outcome: &CraftOutcome) -> String {
        let lost = self.amounts(data, outcome.lost.iter().map(|(id, &n)| (id, n)));
        match outcome.stop {
            Some(CraftStop::Materials) => format!("{} {lost}", self.text("재료 손실", "Destroyed")),
            Some(CraftStop::Ruined) => {
                format!("{} {lost}", self.text("모두 망가짐", "Work ruined"))
            }
            Some(CraftStop::Dark) => self.text("어두워서 중단", "Too dark").into(),
            Some(CraftStop::Morale) => self.text("의욕이 낮아 중단", "Morale too low").into(),
            Some(CraftStop::Bench) => self.text("작업대 필요", "Needs a bench").into(),
            Some(CraftStop::Storage) => self.text("놓을 곳 없음", "No room for it").into(),
            Some(CraftStop::Charges) => self.text("충전량 부족으로 중단", "Out of charges").into(),
            Some(CraftStop::Tool) => self.text("도구가 없어 중단", "Tool is gone").into(),
            None => format!(
                "{} −{}%",
                self.text("실수: 진행도", "Mistake: progress"),
                outcome.setback.div_ceil(100)
            ),
        }
    }

    /// The outcome for a status line without much room.
    fn short_outcome(self, data: &Catalog, outcome: &CraftOutcome) -> String {
        match outcome.stop {
            None => format!(
                "{} −{}%",
                self.text("실수", "Mistake"),
                outcome.setback.div_ceil(100)
            ),
            Some(_) => self.craft_outcome(data, outcome),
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
    pub(crate) fn requirement_rows(
        self,
        data: &Catalog,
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
                    let item = self.item_name_by_id(data, &entry.id);
                    rows.push(format!("{name}  {amount}   {item}"));
                }
            }
        }
        for (i, choices) in req.qualities.iter().enumerate() {
            for (j, entry) in choices.iter().enumerate() {
                let name = group(self.text("기능", "Quality"), i, j, choices.len());
                let quality = self.named(data, Named::Quality, &entry.id);
                rows.push(format!(
                    "{name}  ×{}   {quality} {}",
                    entry.amount, entry.level
                ));
            }
        }
        rows
    }
}

/// Columns that a long product name keeps in a short status line.
const NAME_ROOM: usize = 16;

/// The terminal and the web detail pane use the same batch discount and
/// local work speed. A blocked work site has no completion estimate.
fn recipe_eta(world: &World, recipe: &Recipe, batch: u16, speed: Option<&CraftSpeed>) -> String {
    recipe
        .batch_time(batch)
        .ok()
        .and_then(|moves| match speed {
            Some(speed) => speed.stop().is_none().then(|| speed.time(moves)),
            None => Some(world.craft_time(moves)),
        })
        .map_or_else(|| "?".into(), |moves| seconds(u64::from(moves)))
}

/// The parts that say something, two spaces apart.
fn spaced(parts: &[&str]) -> String {
    let parts: Vec<_> = parts
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect();
    parts.join("  ")
}

impl View {
    pub(super) fn pending_work_line(&self, game: &Mission, cols: u16) -> Option<String> {
        let world = &game.world;
        if world.elapsed_moves() != 0 || game.work_report().is_some() {
            return None;
        }
        let tr = |ko, en| self.language.text(ko, en);
        if let Some((item, action, left)) = world.pending_item_work() {
            use crt_core::crafting::ItemWork;
            let key = match action {
                ItemWork::Study => "B",
                ItemWork::Repair => "M",
                ItemWork::Maintain(_) => "L .",
                ItemWork::Dismantle => "Z",
            };
            return Some(fit_name(
                &format!(
                    "{} #{item}  {}s  {key} {}",
                    tr("이어 할 작업", "Unfinished work"),
                    seconds(u64::from(left)),
                    tr("계속", "resume"),
                ),
                usize::from(cols),
            ));
        }
        let work = world.current_work()?;
        let (job, _) = crt_core::work::Job::of_activity(match work.job.as_str() {
            "butcher_quick" => "ACT_BUTCHER",
            "butcher_full" => "ACT_BUTCHER_FULL",
            "field_dress" => "ACT_FIELD_DRESS",
            "skin_body" => "ACT_SKIN",
            "quarter_body" => "ACT_QUARTER",
            "dismember" => "ACT_DISMEMBER",
            _ => return None,
        })?;
        let (ko, en) = job.name;
        Some(fit_name(
            &format!(
                "{}  {}  {}s",
                tr("이어 할 작업", "Unfinished work"),
                tr(ko, en),
                seconds(u64::from(work.remaining())),
            ),
            usize::from(cols),
        ))
    }

    pub(super) fn craft_feedback(&self, game: &Mission, place: impl Into<Place>) -> Option<String> {
        let place = place.into();
        let width = place.width();
        let tr = |ko, en| self.language.text(ko, en);
        if let Some(work) = game.work_report() {
            use crt_core::crafting::ItemWork;
            let data = game.world.map().catalog();
            let item = match data.item_kind(&work.kind) {
                Some(kind) => self.language.item_name_of(&game.world, kind),
                None => self.language.item_name_by_id(data, &work.kind),
            };
            // Keep action, duration, and outcome intact on narrow screens by
            // trimming the item name first.
            let join_work = |head: &str, name: &str, time: &str, tail: &str| {
                let mut out = String::from(head);
                if !name.is_empty() {
                    out.push_str("  ");
                    out.push_str(name);
                }
                out.push_str(&format!("  {time}s"));
                if !tail.is_empty() {
                    out.push_str("  ");
                    out.push_str(tail);
                }
                out
            };
            let fit_work = |head: &str, name: &str, time: &str, tail: &str| {
                let full = join_work(head, name, time, tail);
                if full.width() <= width {
                    return full;
                }
                let base = join_work(head, "", time, tail);
                let room = width.saturating_sub(base.width().saturating_add(2));
                if !name.is_empty() && room >= 2 {
                    let shrunk = join_work(head, &fit_name(name, room), time, tail);
                    if shrunk.width() <= width {
                        return shrunk;
                    }
                }
                if base.width() <= width {
                    base
                } else {
                    fit_name(&base, width)
                }
            };
            if let Some(n) = work.remaining {
                let key = match work.action {
                    ItemWork::Study => "B",
                    ItemWork::Repair => "M",
                    ItemWork::Maintain(_) => "L .",
                    _ => "Z",
                };
                let hint = format!("{key} {}", tr("계속", "resume"));
                let next = match place {
                    Place::Screen(_) => hint.as_str(),
                    Place::Log => tr("남음", "left"),
                };
                return Some(fit_work(
                    tr("작업 중단", "Paused"),
                    item,
                    &seconds(u64::from(n)),
                    next,
                ));
            }
            let label = if !work.completed {
                tr("작업 중단", "Interrupted")
            } else {
                match work.action {
                    ItemWork::Maintain(ref method) => {
                        let label =
                            self.language
                                .maintenance_label(game.recipes(), method, true, item);
                        let shown = if label.contains(item) { "" } else { item };
                        return Some(fit_work(&label, shown, &seconds(u64::from(work.moves)), ""));
                    }
                    ItemWork::Study => tr("읽기", "Read"),
                    ItemWork::Dismantle => tr("분해", "Dismantled"),
                    ItemWork::Repair if work.gun_repair.is_some() => {
                        use crt_core::crafting::GunRepairStep::*;
                        match work.gun_repair.as_ref().map(|r| r.step) {
                            Some(Accurize) => tr("정밀 조정 완료", "Gun accurized"),
                            Some(OneStep) => tr("총 수리", "Gun repaired"),
                            _ => tr("총 수리 완료", "Gun fully repaired"),
                        }
                    }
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
                                if game.world.garment_adjustments(work.item).is_none() {
                                    tr("보강 실패, 변화 없음", "Not reinforced")
                                } else {
                                    tr("의복 변화 없음", "Garment unchanged")
                                }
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
                    // A lesson takes the place of the losses, so both fit.
                    if let Some(lesson) = work.lesson {
                        use crt_core::crafting::Lesson;
                        result.push_str("  ");
                        result.push_str(match lesson {
                            Lesson::Learned => tr("+1 제작법", "+1 recipe"),
                            Lesson::Another => tr("하나 더 분해", "try again"),
                            Lesson::Unskilled => tr("기술 부족", "low skill"),
                        });
                    } else if let Some(r) = &work.recovery {
                        let lost = r.lost_to_damage.saturating_add(r.lost_to_skill);
                        if lost > 0 {
                            result.push_str(&format!(" {lost} {}", tr("개 손실", "lost")));
                        }
                    }
                    result
                }
            };
            return Some(fit_work(
                label,
                item,
                &seconds(u64::from(work.moves)),
                &extra,
            ));
        }
        let report = game.craft_report()?;
        let recipe = game.recipes()?.get(&report.recipe)?;
        let data = game.world.map().catalog();
        let product = self.language.product(game, recipe);
        let note = |CraftReport { outcome, .. }: &CraftReport| {
            outcome
                .as_ref()
                .map_or_else(String::new, |o| self.language.craft_outcome(data, o))
        };
        if report.completed {
            let time = seconds(u64::from(report.moves));
            let line = match &report.recall {
                Some(recall) if recall.learned => format!(
                    "{}  {time}s  {}  {product}",
                    tr("제작 완료", "Crafted"),
                    tr("+1 제작법", "+1 recipe")
                ),
                recall => {
                    let label = match recall {
                        Some(_) => tr("책 보고 제작", "Crafted from book"),
                        None => tr("제작 완료", "Crafted"),
                    };
                    format!("{label}  {time}s  {product}")
                }
            };
            let line = format!("{line}  {}", note(report));
            return Some(fit_name(line.trim_end(), width));
        }
        let Some(job) = game.world.current_craft() else {
            // Only work that a mistake ruined leaves a report without a job.
            let kept = product.width().min(NAME_ROOM) + 2;
            return Some(note(report))
                .filter(|line| !line.is_empty())
                .map(|line| {
                    let line = fit_name(&line, width.saturating_sub(kept));
                    fit_name(&format!("{line}  {product}"), width)
                });
        };
        let left = seconds(u64::from(game.world.craft_remaining(job)));
        let text = match place {
            Place::Screen(_) => {
                let resume = tr("+> 계속", "+> resume");
                let time = format!("{left}s");
                let full = spaced(&[&note(report), resume, &time, product]);
                if full.width() <= width {
                    full
                } else {
                    // The name of the product stays: the time goes first,
                    // then the words about the outcome get shorter.
                    let outcome = report.outcome.as_ref();
                    let short =
                        outcome.map_or_else(String::new, |o| self.language.short_outcome(data, o));
                    let kept = resume.width() + product.width().min(NAME_ROOM) + 4;
                    let short = fit_name(&short, width.saturating_sub(kept));
                    spaced(&[&short, resume, product])
                }
            }
            Place::Log => format!(
                "{}  {}  {product}  {left}s {}",
                note(report),
                tr("제작 중단", "Craft paused"),
                tr("남음", "left")
            ),
        };
        Some(fit_name(text.trim_start(), width))
    }

    pub(super) fn crafting_panel(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        let game = &session.mission;
        let world = &game.world;
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(72))));
        let menu = &session.crafting;
        let recipes = menu.display_rows(session);
        let quantity = menu.choosing_batch();
        let count = if quantity {
            usize::from(crate::controls::CraftMenu::MAX_BATCH)
        } else {
            recipes.len()
        };
        let active = world.current_craft();
        let batch = active.map_or(menu.batch, |job| job.batch);
        let selected = recipes.get(menu.index);
        if let Some(recipe) = selected.filter(|_| menu.inspecting_result()) {
            return self.recipe_result(session, recipe, width, rows);
        }
        let cursor = if quantity {
            usize::from(batch - 1)
        } else {
            menu.index
        };
        let current = if selected.is_some() { cursor + 1 } else { 0 };
        let tabs = if quantity || menu.editing || !menu.filter.is_empty() {
            None
        } else {
            self.language.recipe_tabs(session, width)
        };
        let prompt = if let Some(job) = active {
            let mut text = format!(
                "{} {},{}   {} {}s",
                tr("작업 위치", "Site"),
                job.origin.x,
                job.origin.y,
                tr("남은 작업", "Remaining"),
                seconds(u64::from(game.world.craft_remaining(job)))
            );
            if world.in_wave(2) {
                let left = u64::from(job.remaining()) * 100 / u64::from(job.total.max(1));
                text.push_str(&format!("   {} {}%", tr("진행", "Done"), 100 - left));
            }
            text
        } else if quantity {
            tr(
                "↑↓ 수량 선택   b 제작 목록",
                "↑↓ Select quantity   b Back to recipes",
            )
            .to_owned()
        } else if let Some([heading, _]) = &tabs {
            heading.clone()
        } else {
            let prefix = tr("/ 검색  ", "/ Filter  ");
            let suffix = if menu.editing { "_" } else { "" };
            let room = width.saturating_sub(prefix.width() + suffix.len());
            format!("{prefix}{}{suffix}", fit_tail(&menu.filter, room))
        };
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {current}/{count}   {} ×{batch}{}   {}",
                    tr("제작", "CRAFT"),
                    tr("일괄제작", "Batch"),
                    if menu.entering_batch() { "_" } else { "" },
                    tr("일시 정지", "PAUSED")
                )),
            ),
            line(&prompt),
            if let Some([_, subcategory]) = &tabs {
                self.paint(WATER, line(subcategory))
            } else {
                rule.clone()
            },
        ];
        // Four list entries and three requirement rows fit in 56 x 21. The
        // line about speed takes the place of one entry.
        let help = (menu.browsing() && menu.editing).then(|| self.language.recipe_filter_help());
        let fixed = if let Some(help) = help {
            // Header, prompt and rules take seven lines, then Enter/Esc.
            8 + help.len() as u16
        } else if world.in_wave(2) {
            18
        } else {
            17
        };
        let page = usize::from(rows.saturating_sub(fixed)).max(1);
        let start = cursor / page * page;
        // The book that explains a recipe the survivor does not know.
        let guide = |id: &str| {
            let catalog = game.recipes()?;
            (!game.knows_recipe(id))
                .then(|| world.recipe_guide(catalog, id))
                .flatten()
        };
        for index in start..start + page {
            let recipe = if quantity {
                selected.filter(|_| index < count)
            } else {
                recipes.get(index)
            };
            if let Some(recipe) = recipe {
                let name = self.language.product(game, recipe);
                let (pointer, color) = if index == cursor {
                    ('>', AMBER)
                } else {
                    (' ', PALE)
                };
                let mark = if guide(&recipe.id).is_some() {
                    tr("[책] ", "[B] ")
                } else if menu.shows_unavailable() && !game.knows_recipe(&recipe.id) {
                    tr("[미습득] ", "[Unknown] ")
                } else {
                    ""
                };
                let favorite = if menu.browsing()
                    && session
                        .scenario_controls
                        .favorite_recipes
                        .contains(&recipe.id)
                {
                    "* "
                } else {
                    ""
                };
                let amount = if quantity {
                    format!("×{}  ", index + 1)
                } else {
                    String::new()
                };
                lines.push(self.paint(
                    color,
                    line(&format!(
                        "{pointer} {:>4}   {amount}{favorite}{mark}{name}",
                        index + 1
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
        if let Some(help) = help {
            lines.extend(help.iter().map(|s| line(s)));
            lines.push(self.paint(
                AMBER,
                line(tr("Enter 검색   Esc 취소", "Enter Search   Esc Cancel")),
            ));
            return lines;
        }
        if let Some(recipe) = selected {
            let data = world.map().catalog();
            let amount = recipe
                .output(data, batch)
                .map_or_else(|_| "?".into(), |n| n.to_string());
            let catalog = game.recipes().expect("crafting catalog");
            let speed = world.craft_speed(catalog, &recipe.id, batch);
            let eta = recipe_eta(world, recipe, batch, speed.as_ref());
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
                if let Some(book) = guide(&recipe.id) {
                    text.push_str(&format!("   {} {}", tr("책", "Book"), book.level));
                }
                let bonus = if speed.is_some() {
                    world.craft_dice(id)
                } else {
                    world.craft_bonus_dice(id)
                };
                if bonus != 0 {
                    text.push_str(&format!("   {} {bonus:+}", tr("기술 주사위", "Skill dice")));
                }
                text
            } else {
                tr("필요 기술 없음", "No primary skill").into()
            };
            lines.push(line(&skill));
            if let Some(speed) = &speed {
                lines.push(line(&self.language.speed_line(speed)));
            }
            let missing = world.craft_missing(catalog);
            let missing = self
                .language
                .amounts(data, missing.iter().map(|(id, count)| (id, *count)));
            let availability = match world.craft_availability(catalog, &recipe.id, batch) {
                Ok(_) if !missing.is_empty() => self.paint(
                    MINT,
                    line(&format!("{} {missing}", tr("보충할 재료", "Will add"))),
                ),
                Ok(avail) => {
                    let mut text = if avail.owing {
                        tr("충전량을 5%마다 나눠 씀", "Charges paid per 5%")
                    } else {
                        tr("제작 가능", "Ready to craft")
                    }
                    .to_owned();
                    if let Some(guide) = guide(&recipe.id) {
                        let name = self.language.item_name_by_id(data, &guide.book);
                        text.push_str(&format!("   {}: {name}", tr("책", "Book")));
                    }
                    self.paint(MINT, line(&text))
                }
                Err(error) => {
                    let reason = error.to_string();
                    let text = if !missing.is_empty() && reason.starts_with("missing accessible") {
                        format!(
                            "{} {missing}",
                            tr("재료나 도구 부족", "Missing parts or tools")
                        )
                    } else {
                        self.language.craft_problem(&reason).into()
                    };
                    self.paint(DANGER, line(&text))
                }
            };
            lines.push(availability);
            let details = self.language.requirement_rows(
                data,
                &recipe.requirements,
                &recipe.required_skills,
                batch,
            );
            let first = if details.is_empty() {
                0
            } else {
                menu.detail + 1
            };
            let scroll = if menu.browsing() { "[ ]" } else { "A/D" };
            lines.push(self.paint(
                WATER,
                line(&format!(
                    "{scroll} {first}/{}   {}",
                    details.len(),
                    tr("각 묶음마다 한 가지 필요", "One option required per group")
                )),
            ));
            for i in menu.detail..menu.detail + 3 {
                lines.push(details.get(i).map_or_else(String::new, |text| line(text)));
            }
        }
        lines.push(rule);
        if menu.browsing() {
            lines.push(self.paint(
                AMBER,
                line(tr(
                    "↑↓ 선택   b 묶음   e 결과   Enter 제작",
                    "↑↓ Select   b Batch   e Result   Enter Craft",
                )),
            ));
            lines.push(line(tr(
                "f 검색   r 초기화   * 즐겨찾기   s 숨김   Esc 닫기",
                "f Filter   r Reset   * Favorite   s Hide   Esc Back",
            )));
        } else if menu.editing {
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
                line(
                    if active.is_some_and(|job| job.zone != world.active_zone()) {
                        if world.craft_spills() {
                            tr(
                                "X 포기 (액체는 버리고 나머지는 작업한 곳에 남음)",
                                "X abandon (liquid is lost, the rest stays there)",
                            )
                        } else {
                            tr(
                                "X 포기 (재료는 작업한 곳에 남음)",
                                "X abandon (parts stay at the work site)",
                            )
                        }
                    } else if world.craft_spills() {
                        tr(
                            "> 10분까지 계속   X 포기 (액체는 버림)",
                            "> Resume up to 10 min   X abandon (spills liquid)",
                        )
                    } else if active.is_some() {
                        tr(
                            "> 10분까지 계속   X 작업 포기",
                            "> Resume up to 10 min   X abandon",
                        )
                    } else {
                        tr(
                            "J/K 선택   [ ] 수량   * 직접 입력   . 제작",
                            "J/K select  [ ] batch  * set batch  . craft",
                        )
                    },
                ),
            ));
            lines.push(line(tr(
                "+ / Esc 닫기   P 저장   R 재시작   Q 종료",
                "+ / Esc back   P save   R restart   Q quit",
            )));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu indents a refusal by two columns and cuts it after 52 more at
    /// the smallest screen. Each reason must fit there in both languages.
    #[test]
    fn every_refusal_fits_the_smallest_screen() {
        let reasons = [
            "not enough liquid storage",
            "cannot carry liquid product",
            "liquid product requires two hands",
            "return to the crafting site",
            "missing accessible materials, charged tools or required qualities",
            "no place for products",
            "too dark to craft",
            "morale is too low to craft",
            "the work is too large for this place",
            "anything else",
        ];
        for language in [Language::Ko, Language::En] {
            for reason in reasons {
                let text = language.craft_problem(reason);
                assert!(text.width() <= 52, "{} {text}", text.width());
            }
        }
    }

    /// What: the `u` footer action in crafting names recipe availability
    /// (`Show unavailable` / `Hide unavailable` and Korean equivalents).
    /// Why: BN `TOGGLE_UNAVAILABLE` toggles unavailable recipes, not unknown
    /// ones (#263). How: open crafting on a shelter session and press `u`.
    #[test]
    fn crafting_unavailable_toggle_names_availability() {
        let mut game = crate::client::tests::shelter();
        let mut desk = crate::client::tests::Table::new(&game);
        desk.done(
            crate::client::Command::Action { id: "craft".into() },
            &mut game,
        );
        let label = |game: &Session, lang: Language| {
            lang.choices(game)
                .into_iter()
                .find(|item| item.key == Some('u'))
                .expect("u action in crafting")
                .label
        };
        assert_eq!(label(&game, Language::En), "Show unavailable");
        assert_eq!(label(&game, Language::Ko), "이용 불가 보기");
        desk.type_keys("u", &mut game);
        assert_eq!(label(&game, Language::En), "Hide unavailable");
        assert_eq!(label(&game, Language::Ko), "이용 불가 숨기기");
    }
}

#[cfg(test)]
#[path = "crafting/furniture_tests.rs"]
mod furniture_tests;
