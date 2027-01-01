//! The coloured text of `recipe_info` in crafting_gui.cpp and of the stages in
//! construction.cpp. The page wraps the lines, so they stay whole here.

use crt_core::{
    crafting::{Component, CraftSpeed, CraftStop, Quality, Recipe, Requirements, WorkPlace},
    Catalog, Described, Named, MOVES_PER_TURN,
};

use super::Language;
use crate::{
    controls::{homestead::browser::around, BuildRow},
    mission::Mission,
};

/// One line: its parts and the terminal colour of each.
pub(super) type TextLine = Vec<(String, u8)>;

pub(super) const RED: u8 = 1;
pub(super) const GREEN: u8 = 2;
pub(super) const CYAN: u8 = 6;
pub(super) const GRAY: u8 = 7;
const DARK: u8 = 8;
const LIGHT_RED: u8 = 9;
const YELLOW: u8 = 11;
const LIGHT_BLUE: u8 = 12;
const WHITE: u8 = 15;

/// A label and its value.
pub(super) fn pair(label: &str, value: impl Into<String>, fg: u8) -> TextLine {
    vec![(format!("{label} "), GRAY), (value.into(), fg)]
}

pub(super) fn plain(text: &str) -> TextLine {
    vec![(text.into(), GRAY)]
}

/// Join coloured parts with a separator in its own colour.
fn joined(parts: Vec<(String, u8)>, separator: &str, fg: u8) -> TextLine {
    let mut line = TextLine::new();
    for part in parts {
        if !line.is_empty() {
            line.push((separator.into(), fg));
        }
        line.push(part);
    }
    line
}

impl Language {
    /// `to_string( time_duration )`: the two largest units.
    pub(super) fn long_duration(self, moves: u32) -> String {
        let turns = moves / MOVES_PER_TURN;
        let units = [
            (86_400, "일", "day"),
            (3_600, "시간", "hour"),
            (60, "분", "minute"),
            (1, "초", "second"),
        ];
        let first = units.iter().position(|u| turns >= u.0).unwrap_or(3);
        let mut left = turns;
        let mut parts = Vec::new();
        for (size, ko, en) in units.into_iter().skip(first).take(2) {
            let n = left / size;
            left %= size;
            if n > 0 || turns == 0 {
                let plural = if n == 1 { "" } else { "s" };
                let en = format!("{n} {en}{plural}");
                parts.push(self.text(&format!("{n}{ko}"), &en).to_owned());
            }
        }
        parts.join(self.text(" ", " and "))
    }

    /// Every group of alternatives, each with the colour of BN: green for
    /// what is at hand, dark for the others of a met group, red without any.
    pub(super) fn requirement_text(
        self,
        game: &Mission,
        req: &Requirements,
        batch: u16,
    ) -> Vec<TextLine> {
        let data = game.world.map().catalog();
        let met = |req: Requirements| {
            game.recipes()
                .is_some_and(|r| game.world.check_requirements(r, &req, batch).is_ok())
        };
        let group = |names: Vec<String>, whole: bool, each: &dyn Fn(usize) -> bool| {
            let single = names.len() == 1;
            let mut parts: Vec<(String, u8)> = Vec::new();
            for (i, name) in names.into_iter().enumerate() {
                let fg = match whole {
                    false => RED,
                    true if single || each(i) => GREEN,
                    true => DARK,
                };
                if !parts.contains(&(name.clone(), fg)) {
                    parts.push((name, fg));
                }
            }
            parts.sort();
            let mut line = vec![("> ".to_owned(), GRAY)];
            line.extend(joined(parts, self.text(" 또는 ", " OR "), WHITE));
            line
        };
        let mut lines = vec![plain(self.text("필요한 도구:", "Tools required:"))];
        if req.tools.is_empty() && req.qualities.is_empty() {
            lines.push(pair(">", self.text("없음", "NONE"), GREEN));
        }
        let quality = |rows: &[Quality]| Requirements {
            qualities: vec![rows.to_vec()],
            ..Default::default()
        };
        for choices in &req.qualities {
            let names = choices.iter().map(|q| self.quality_text(data, q)).collect();
            lines.push(group(names, met(quality(choices)), &|i| {
                met(quality(&choices[i..=i]))
            }));
        }
        let tool = |rows: &[Component]| Requirements {
            tools: vec![rows.to_vec()],
            ..Default::default()
        };
        for choices in &req.tools {
            let names = choices.iter().map(|c| self.tool_text(data, c, batch));
            lines.push(group(names.collect(), met(tool(choices)), &|i| {
                met(tool(&choices[i..=i]))
            }));
        }
        if !req.components.is_empty() {
            lines.push(plain(self.text("필요 재료:", "Components required:")));
        }
        let part = |rows: &[Component]| Requirements {
            components: vec![rows.to_vec()],
            ..Default::default()
        };
        let stock = game.world.nearby_materials();
        for choices in &req.components {
            let names = choices.iter().map(|c| {
                let have = stock.get(c.id.as_str()).copied().unwrap_or(0);
                self.part_text(data, c, batch, have)
            });
            lines.push(group(names.collect(), met(part(choices)), &|i| {
                met(part(&choices[i..=i]))
            }));
        }
        lines
    }

    pub(super) fn quality_text(self, data: &Catalog, need: &Quality) -> String {
        let name = self.named(data, Named::Quality, &need.id);
        let (count, level) = (need.amount, need.level);
        let plural = if count == 1 { "" } else { "s" };
        self.text(
            &format!("{name} {level}단계 도구 {count}개"),
            &format!("{count} tool{plural} with {name} of {level} or more."),
        )
        .to_owned()
    }

    pub(super) fn tool_text(self, data: &Catalog, need: &Component, batch: u16) -> String {
        let name = self.item_name_by_id(data, &need.id);
        if need.count <= 0 {
            return name.to_owned();
        }
        let total = i64::from(need.count) * i64::from(batch);
        let plural = if total == 1 { "" } else { "s" };
        self.text(
            &format!("{name}({total} 충전량)"),
            &format!("{name} ({total} charge{plural})"),
        )
        .to_owned()
    }

    /// `item_comp::to_string`: the needed amount, and what is at hand if there
    /// is any.
    fn part_text(self, data: &Catalog, need: &Component, batch: u16, have: u64) -> String {
        let name = self.item_name_by_id(data, &need.id);
        let total = i64::from(need.count.unsigned_abs()) * i64::from(batch);
        let charges = data
            .item_definition(&need.id)
            .is_some_and(|def| def.count_by_charges);
        let (ko, en) = match have {
            0 => (String::new(), String::new()),
            have => (format!("/보유 {have}"), format!(" of {have}")),
        };
        let (ko, en) = if charges {
            (
                format!("{name} ({total}{ko})"),
                format!("{name} ({total}{en})"),
            )
        } else {
            (format!("{name} {total}{ko}"), format!("{total} {name}{en}"))
        };
        self.text(&ko, &en).to_owned()
    }

    /// `required_skills_as_string`: the level of the survivor and the needed one.
    fn skill_line<'a>(
        self,
        game: &Mission,
        label: &str,
        skills: impl Iterator<Item = (&'a String, u8)>,
    ) -> TextLine {
        let mut line = vec![(format!("{label} "), GRAY)];
        for (id, need) in skills {
            if line.len() > 1 {
                line.push((", ".into(), GRAY));
            }
            let level = game.training().map_or(0, |training| training.level(id));
            line.push((format!("{} ", self.skill(id)), CYAN));
            let fg = if need > level { YELLOW } else { GREEN };
            line.push((format!("({level}/{need})"), fg));
        }
        if line.len() == 1 {
            line.push((self.text("없음", "none").into(), CYAN));
        }
        line
    }

    fn speed_text(self, speed: &CraftSpeed) -> Vec<TextLine> {
        let percent = |n: f32| (n * 100.).round() as i32;
        let place = match speed.place {
            WorkPlace::Hands => ("손", "Hands"),
            WorkPlace::Ground => ("지면", "Ground"),
            WorkPlace::Bench => ("작업대", "Workbench"),
        };
        let causes: Vec<_> = [
            (place, speed.bench),
            (("조명", "Light"), speed.light),
            (("의욕", "Morale"), speed.morale),
            (("특성", "Traits"), speed.traits),
            (("몸 상태", "Body"), speed.body),
        ]
        .into_iter()
        .filter(|&(_, n)| percent(n) != 100)
        .collect();
        let label = self.text("속도 수정치:", "Speed modifiers:");
        if causes.is_empty() {
            return vec![pair(label, self.text("없음", "none"), CYAN)];
        }
        let total = f64::from(speed.rate()) / 10_000.;
        let mut lines = vec![plain(label)];
        for ((ko, en), n) in std::iter::once((("총합", "Total"), total as f32)).chain(causes) {
            let n = percent(n);
            let fg = match n.cmp(&100) {
                std::cmp::Ordering::Less => RED,
                std::cmp::Ordering::Equal => GRAY,
                std::cmp::Ordering::Greater => GREEN,
            };
            let label = format!("> {}:", self.text(ko, en));
            lines.push(pair(&label, format!("{n}%"), fg));
        }
        lines
    }

    /// `Origin:` header line above construction stages (per-tile mod origin is
    /// not yet stored on `Catalog`, so default matches BN's base catalog).
    pub(super) fn construction_origin_line(self) -> TextLine {
        vec![(
            format!(
                "{} '{}'",
                self.text("출처:", "Origin:"),
                self.text("Bright Nights", "Bright Nights")
            ),
            LIGHT_BLUE,
        )]
    }

    fn construction_speed_text(self, game: &Mission) -> Vec<TextLine> {
        let percent = |n: f32| (n * 100.).round() as i32;
        let (assistants, traits, game_option) = game.world.construction_speed_factors();
        let total = assistants * traits * game_option;
        let causes: Vec<_> = [
            (("조수", "Assistants"), assistants),
            (("특성", "Traits"), traits),
            (("게임 설정", "Game option"), game_option),
        ]
        .into_iter()
        .filter(|&(_, n)| percent(n) != 100)
        .collect();
        let label = self.text("속도 수정치:", "Speed modifiers:");
        if causes.is_empty() && percent(total) == 100 {
            return vec![pair(label, self.text("없음", "none"), CYAN)];
        }
        let mut lines = vec![plain(label)];
        for ((ko, en), n) in std::iter::once((("총합", "Total"), total)).chain(causes) {
            let n = percent(n);
            let fg = match n.cmp(&100) {
                std::cmp::Ordering::Less => RED,
                std::cmp::Ordering::Equal => GRAY,
                std::cmp::Ordering::Greater => GREEN,
            };
            let label = format!("> {}:", self.text(ko, en));
            lines.push(pair(&label, format!("{n}%"), fg));
        }
        lines
    }

    /// One stage of `construction_menu`, from its name to its components.
    pub(super) fn stage_text(
        self,
        game: &Mission,
        number: usize,
        stage: BuildRow,
    ) -> Vec<TextLine> {
        let world = &game.world;
        let data = world.map().catalog();
        let tr = |ko, en| self.text(ko, en);
        let mut lines = Vec::new();
        if let BuildRow::Build(plan) = stage {
            let terrain = plan.post_terrain.as_deref();
            let made = terrain
                .and_then(|id| data.terrain(id).map(|def| (def, Described::Terrain)))
                .or_else(|| {
                    let def = data.furniture(plan.post_furniture.as_deref()?)?;
                    Some((def, Described::Furniture))
                });
            if let Some((def, kind)) = made {
                let label = format!("{}{number}:", tr("단계/종류 #", "Stage/Variant #"));
                lines.push(pair(&label, self.terrain_or_furniture_name(def), LIGHT_RED));
                let cost = def.cost.to_string();
                lines.push(pair(tr("이동력 소모:", "Move cost:"), cost, CYAN));
                let bash = match &def.site.bash {
                    Some(bash) => format!("{} - {}", bash.min, bash.max),
                    None => tr("파괴 불가", "Indestructible").to_owned(),
                };
                lines.push(pair(tr("파괴 강도:", "Bash str:"), bash, CYAN));
                if let Some(about) = self.catalog_description(data, kind, &def.id) {
                    lines.push(pair(tr("결과:", "Result:"), about, CYAN));
                }
            }
        }
        if stage.skills().is_empty() {
            lines.push(plain(tr("필요한 기술이 없습니다.", "No skills required.")));
        } else {
            let mut line = vec![(format!("{} ", tr("필요 기술:", "Required skills:")), GRAY)];
            for (id, &need) in stage.skills() {
                if line.len() > 1 {
                    line.push((", ".into(), GRAY));
                }
                let level = game.training().map_or(0, |training| training.level(id));
                let fg = match (level, need) {
                    (level, need) if level < need => RED,
                    (level, need) if u16::from(level) * 4 < u16::from(need) * 5 => LIGHT_BLUE,
                    _ => GREEN,
                };
                line.push((format!("{} ({need})", self.skill(id)), fg));
            }
            lines.push(line);
        }
        if let BuildRow::Build(plan) = stage {
            let furniture = plan.pre_furniture.as_deref();
            let before = furniture
                .and_then(|id| data.furniture(id))
                .or_else(|| data.terrain(plan.pre_terrain.as_deref()?));
            if let Some(def) = before {
                // BN colours what stands on one of the squares around.
                let near = around(game).any(|cell| {
                    cell.terrain.id == def.id || cell.furniture.is_some_and(|f| f.id == def.id)
                });
                let fg = if near { GREEN } else { RED };
                let name = self.terrain_or_furniture_name(def);
                lines.push(pair(tr("필요:", "Requires:"), name, fg));
            }
        }
        if let BuildRow::Build(plan) = stage {
            if let Some(note) = &plan.rules.note {
                let note = self
                    .lookup_inline(note, None, None)
                    .unwrap_or_else(|| self.creation_fallback("construction_note", note, false));
                lines.push(pair(tr("주석:", "Annotation:"), note, CYAN));
            }
        }
        let moves = world.construction_time(stage.moves());
        lines.push(pair(
            tr("제작 요구 시간:", "Time to complete:"),
            self.long_duration(moves),
            CYAN,
        ));
        lines.extend(self.construction_speed_text(game));
        if let Some(req) = game
            .recipes()
            .and_then(|r| r.resolve(stage.requirements()).ok())
        {
            lines.extend(self.requirement_text(game, &req, 1));
        }
        lines
    }

    /// `draw_can_craft_indicator`: the note in the corner and its background.
    pub(super) fn craft_pace(self, speed: &CraftSpeed) -> (String, u8) {
        let percent = speed.rate() / 100;
        match speed.stop() {
            Some(CraftStop::Dark) => (
                self.text("제작하기엔 너무 어두움", "too dark to craft")
                    .into(),
                RED,
            ),
            Some(_) => (
                self.text(
                    "제대로 제작하기에 너무 슬픔",
                    "too sad to craft effectively",
                )
                .into(),
                RED,
            ),
            None if percent < 100 => {
                let ko = format!("제작 느려짐 {percent}%");
                let en = format!("crafting is slow {percent}%");
                (self.text(&ko, &en).to_owned(), YELLOW)
            }
            None => (self.text("제작가능", "craftable").into(), GREEN),
        }
    }

    /// The same note for the first stage of a construction.
    pub(super) fn build_pace(self, game: &Mission, stage: BuildRow) -> Option<(String, u8)> {
        let base = stage.moves();
        let adjusted = game.world.construction_time(base);
        if base == 0 || adjusted == 0 {
            return None;
        }
        let percent = (100. * f64::from(base) / f64::from(adjusted)).round();
        let ko = format!("건설 속도 {percent}%");
        let en = format!("Construction speed {percent}%");
        let fg = if percent < 100. { YELLOW } else { GREEN };
        Some((self.text(&ko, &en).to_owned(), fg))
    }

    /// `recipe_info`: the whole middle column of the crafting window.
    pub(super) fn recipe_text(
        self,
        game: &Mission,
        recipe: &Recipe,
        batch: u16,
        speed: Option<&CraftSpeed>,
    ) -> Vec<TextLine> {
        let data = game.world.map().catalog();
        let tr = |ko, en| self.text(ko, en);
        let used = recipe.skill_used.iter().map(|id| (id, recipe.difficulty));
        let others = recipe.required_skills.iter().map(|(id, &n)| (id, n));
        let mut lines = vec![
            self.skill_line(game, tr("주요 기술:", "Primary skill:"), used),
            self.skill_line(game, tr("보조 기술:", "Other skills:"), others),
        ];
        let time = recipe.batch_time(batch).ok().map(|moves| match speed {
            Some(speed) if speed.stop().is_none() => speed.time(moves),
            Some(_) => moves,
            None => game.world.craft_time(moves),
        });
        let time = time.map_or_else(|| "?".into(), |moves| self.long_duration(moves));
        lines.push(pair(tr("제작 요구 시간:", "Time to complete:"), time, CYAN));
        let savings = match recipe.batch_time_factors {
            Some([percent, size]) if size != 0 => self
                .text(
                    &format!("{percent}%, {size}개 이상 필요"),
                    &format!("{percent}% at >{size} units"),
                )
                .to_owned(),
            _ => tr("없음", "none").to_owned(),
        };
        let label = tr("일괄 제작시 시간 절약:", "Batch time savings:");
        lines.push(pair(label, savings, CYAN));
        if let Some(speed) = speed {
            lines.extend(self.speed_text(speed));
        }
        if let Some(makes) = recipe.output(data, 1).ok().filter(|&n| n > 1) {
            let label = tr("제작시 완성:", "Recipe makes:");
            lines.push(pair(label, makes.to_string(), CYAN));
        }
        let dark = [
            ("BLIND_NO_EFFECT", "소용없음", "Effortless"),
            ("BLIND_EASY", "쉬움", "Easy"),
            ("BLIND_HARD", "어색함", "Awkward"),
            ("BLIND_NEARLY_IMPOSSIBLE", "매우 어려움", "Very Hard"),
            ("BLIND_IMPOSSIBLE", "불가능", "Impossible"),
        ]
        .into_iter()
        .find(|(flag, ..)| recipe.flags.contains(*flag))
        .map_or(("보통", "Reasonable"), |(_, ko, en)| (ko, en));
        lines.push(pair(
            tr("무광원 제작 가능 여부?", "Craftable in the dark?"),
            tr(dark.0, dark.1),
            CYAN,
        ));
        let (nearby, fg) = match game.world.nearby_amount(&recipe.result) {
            0 => ("0".to_owned(), GRAY),
            n if n > 9000 => {
                let boast = tr("8000, 9000... 큭, 스카우터가!", "It's Over 9000!!!");
                (boast.to_owned(), RED)
            }
            n => (n.to_string(), YELLOW),
        };
        lines.push(pair(tr("인근 갯수:", "Nearby:"), nearby, fg));
        let known = game.knows_recipe(&recipe.id);
        let book = game
            .recipes()
            .filter(|_| !known)
            .and_then(|catalog| game.world.recipe_guide(catalog, &recipe.id));
        if !known && book.is_none() {
            lines.push(vec![(tr("알고 있지 않음", "Not known").into(), RED)]);
        }
        if !recipe.byproducts.is_empty() {
            lines.push(plain(tr("부산물:", "Byproducts:")));
        }
        for (id, &n) in &recipe.byproducts {
            let made = Component {
                id: id.clone(),
                count: n as i32,
                recoverable: false,
            };
            lines.push(plain(&format!(
                "> {}",
                self.part_text(data, &made, batch, 0)
            )));
        }
        lines.extend(self.requirement_text(game, &recipe.requirements, batch));
        if !known {
            lines.push(plain(tr(
                "아직 암기하지 않은 제작법",
                "Recipe not memorized yet",
            )));
        }
        if let Some(book) = book {
            let name = self.item_name_by_id(data, &book.book);
            lines.push(pair(tr("다음에 적혀 있음:", "Written in:"), name, CYAN));
        }
        lines
    }
}
