//! The first page describes the resolved survivor. Its causes of the mood and
//! the other two lists scroll by entries, so a resize can show more rows
//! without losing the top one.

use crt_core::character::{Attributes, CharacterProfile, MoraleSource, MoraleSubject, Training};
use crt_core::Catalog;
use unicode_width::UnicodeWidthStr;

use super::{fit_name, Language, View, AMBER, DANGER, DIM, MINT, PALE, RUST, WATER};
use crate::{controls::Session, mission::Mission};

/// Active trait/mutation ids for the survivor sheet (`@`), reflecting
/// acquired and purified mutations when mutations are enabled.
pub(super) fn survivor_trait_ids<'a>(
    world: &'a crt_core::World<'_>,
    profile: &'a CharacterProfile,
) -> Vec<&'a str> {
    if world.mutations_enabled() {
        world.mutations().map(|m| m.id.as_str()).collect()
    } else {
        profile.traits.iter().map(String::as_str).collect()
    }
}

/// BN `mutation_branch::get_display_color` gives special traits precedence
/// over point costs. Use the same palette entry for all three clients.
pub(super) fn trait_color(data: &Catalog, id: &str) -> u8 {
    let name = match data.mutation(id) {
        None => "white",
        Some(m) if m.threshold || m.profession => "white",
        Some(m) if m.debug => "light_cyan",
        Some(m) if m.mixed_effect => "pink",
        Some(m) if m.points > 0 => "light_green",
        Some(m) if m.points < 0 => "light_red",
        Some(_) => "yellow",
    };
    super::campaign::map_colors(name).0
}

/// The two combat ratings precede the skill level even if their value is zero.
/// Resolve the skill before translating its name.
pub(super) fn skill_rating(world: &crt_core::World<'_>, id: &str) -> Option<String> {
    match id {
        "dodge" => Some(format!("{:.1}", world.effective_dodge())),
        "unarmed" => Some(world.empty_hand_base_damage().to_string()),
        _ => None,
    }
}

impl Language {
    pub(crate) fn skill(self, id: &str) -> &str {
        match id {
            "barter" => self.text("흥정", "Bartering"),
            "speech" => self.text("대화술", "Speaking"),
            "computer" => self.text("컴퓨터", "Computers"),
            "firstaid" => self.text("응급치료", "First Aid"),
            "mechanics" => self.text("기계공학", "Mechanics"),
            "traps" => self.text("함정설치", "Trapping"),
            "driving" => self.text("운전", "Driving"),
            "swimming" => self.text("운동", "Athletics"),
            "fabrication" => self.text("제작", "Fabrication"),
            "cooking" => self.text("요리", "Cooking"),
            "tailor" => self.text("재봉", "Tailoring"),
            "survival" => self.text("생존술", "Survival"),
            "electronics" => self.text("전자공학", "Electronics"),
            "archery" => self.text("궁술", "Archery"),
            "gun" => self.text("사격술", "Marksmanship"),
            "launcher" => self.text("유탄 발사기", "Launchers"),
            "pistol" => self.text("권총", "Handguns"),
            "rifle" => self.text("소총", "Rifles"),
            "shotgun" => self.text("산탄총", "Shotguns"),
            "smg" => self.text("기관단총", "Submachine Guns"),
            "throw" => self.text("투척", "Throwing"),
            "melee" => self.text("근접전투", "Melee"),
            "bashing" => self.text("타격무기", "Bashing Weapons"),
            "cutting" => self.text("절단무기", "Cutting Weapons"),
            "dodge" => self.text("회피", "Dodging"),
            "stabbing" => self.text("관통무기", "Piercing Weapons"),
            "unarmed" => self.text("비무장전투", "Unarmed Combat"),
            "weapon" => self.text("무기", "Weapon"),
            "magic" => self.text("신비학", "Arcana"),
            "spellcraft" => self.text("주문 제작", "Spellcraft"),
            _ => id,
        }
    }

    /// A mood entry without the name of its item, for which `%s` stands.
    /// The data has the English text. Entries of a mod have only that.
    pub(super) fn morale<'a>(self, id: &'a str, data: &'a Catalog) -> &'a str {
        let english = match id {
            MoraleSource::RECENT => "Recent events",
            "morale_damaged_soul" => "Damaged soul",
            _ => data.morale_type(id).map_or(id, |kind| kind.text.as_str()),
        };
        if let Some(found) = self.lookup_inline(english, None, None) {
            return found;
        }
        if !self.korean() {
            return english;
        }
        match id.strip_prefix("morale_").unwrap_or(id) {
            MoraleSource::RECENT => "최근에 겪은 일",
            "damaged_soul" => "손상된 영혼",
            "food_good" => "%s 즐김",
            "food_hot" => "따뜻한 식사",
            "food_cold" => "시원한 간식",
            "food_very_cold" => "얼음 간식",
            "chat" => "즐거운 대화",
            "ate_with_table" => "식탁에서 식사",
            "ate_without_table" => "짐승처럼 식사",
            "music" => "음악",
            "honey" => "꿀을 맛봄",
            "game" => "게임을 함",
            "marloss" => "말로스의 희열",
            "mutagen" => "변이에 대한 기대",
            "feeling_good" => "좋은 기분",
            "shower" => "샤워함",
            "bath" => "목욕",
            "cleansed_self" => "몸을 씻음",
            "support" => "격려를 받음",
            "photos" => "사진을 봄",
            "craving_nicotine" => "니코틴 갈망",
            "craving_caffeine" => "카페인 갈망",
            "craving_alcohol" => "술 갈망",
            "craving_opiate" => "아편제 갈망",
            "craving_speed" => "각성제 갈망",
            "craving_cocaine" => "코카인 갈망",
            "craving_crack" => "크랙 갈망",
            "craving_mutagen" => "변이원 갈망",
            "craving_diazepam" => "디아제팜 갈망",
            "craving_marloss" => "말로스 갈망",
            "food_bad" => "%s 맛없음",
            "cannibal" => "인육을 먹음",
            "vegetarian" => "고기를 먹음",
            "meatarian" => "채소를 먹음",
            "antifruit" => "과일을 먹음",
            "lactose" => "유당 불내증",
            "antijunk" => "정크 푸드를 먹음",
            "antiwheat" => "밀 알레르기",
            "antinut" => "견과류 알레르기",
            "sweettooth" => "단 음식을 즐김",
            "no_digest" => "소화할 수 없는 음식",
            "wet" => "젖음",
            "dried_off" => "몸을 말림",
            "cold" => "추위",
            "hot" => "더위",
            "feeling_bad" => "나쁜 기분",
            "killed_innocent" => "무고한 사람을 죽임",
            "killed_friend" => "친구를 죽임",
            "killed_monster" => "살생의 죄책감",
            "mutilate_corpse" => "시신 훼손의 죄책감",
            "mutagen_elf" => "요정 변이",
            "mutagen_chimera" => "키메라 변이",
            "mutagen_mutation" => "변이",
            "moodswing" => "감정 기복",
            "book" => "%s 읽음",
            "comfy" => "편안한 자리",
            "scream" => "섬뜩한 비명을 들음",
            "perm_masochist" => "피학 성향",
            "perm_noface" => "얼굴이 없음",
            "perm_fpmode_on" => "기운이 넘침",
            "perm_hoarder" => "저장 강박",
            "perm_fancy" => "멋진 차림",
            "perm_optimist" => "낙천적",
            "perm_badtemper" => "성마름",
            "perm_constrained" => "불편한 장비",
            "perm_nomad" => "방랑벽",
            "game_found_kitten" => "고양이를 찾음 <3",
            "haircut" => "머리를 자름",
            "shave" => "면도함",
            "vomited" => "구토함",
            "play_with_pet" => "동물과 놀아 줌",
            "pyromania_startfire" => "불을 붙임",
            "pyromania_nearfire" => "불 곁에 머묾",
            "pyromania_nofire" => "불에 대한 갈망",
            "killer_has_killed" => "최근에 죽임",
            "killer_need_to_kill" => "살해 충동",
            "butcher" => "인간 도축의 기억",
            "gravedigger" => "무덤을 파헤침",
            "funeral" => "장례를 치름",
            "tree_communion" => "나무와 교감함",
            "accomplishment" => "성취감",
            "failure" => "실패",
            "high" => "약에 취함",
            "drunk" => "술에 취함",
            "xanax" => "자낙스",
            "valium" => "항경련제",
            "nicotine" => "니코틴",
            "indoor_misery" => "폐소공포",
            "outdoor_misery" => "광장공포",
            "clutter_intolerant" => "어수선한 주변",
            "perm_debug" => "디버그 의욕",
            _ => english,
        }
    }
}

impl View {
    /// Paint an effective stat value, appending `(base)` when modified.
    pub(super) fn paint_stat(&self, cur: u8, base: Option<u8>, neutral: Option<u8>) -> String {
        if let Some(orig) = base.filter(|&orig| orig != cur) {
            let tone = if cur > orig { MINT } else { DANGER };
            format!(
                "{}{}",
                self.paint(tone, cur),
                self.paint(DIM, format!("({orig})"))
            )
        } else {
            match neutral {
                Some(tone) => self.paint(tone, cur),
                None => cur.to_string(),
            }
        }
    }

    /// Build the `Stamina ... STR ... DEX ... Melee ...` header row for `I`,
    /// displaying effective stats with `(base)` when modified while keeping the
    /// row within `cols`.
    pub(super) fn inventory_stat_line(
        &self,
        game: &Mission,
        base: crt_core::Survivor,
        cols: u16,
        gap: &str,
    ) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let world = &game.world;
        let (effective, orig) = if world.controlled_companion().is_some() {
            (base, None)
        } else {
            let start = Attributes {
                strength: base.strength,
                dexterity: base.dexterity,
                ..Default::default()
            };
            let lasting = world.base_attributes(start);
            (world.effective_survivor().unwrap_or(base), Some(lasting))
        };
        let stamina = self.stamina(game, effective);
        let str_label = tr("힘", "STR");
        let dex_label = tr("민첩", "DEX");
        let melee_label = tr("근접전투", "Melee");
        let full = format!(
            "  {stamina}   {str_label} {}{gap}{dex_label} {}{gap}{melee_label} {}",
            self.paint_stat(effective.strength, orig.map(|b| b.strength), None),
            self.paint_stat(effective.dexterity, orig.map(|b| b.dexterity), None),
            effective.melee,
        );
        if super::screen::painted_width(&full) <= usize::from(cols) {
            return full;
        }
        let compact = format!(
            "  {stamina} {str_label} {} {dex_label} {} {melee_label} {}",
            self.paint_stat(effective.strength, orig.map(|b| b.strength), None),
            self.paint_stat(effective.dexterity, orig.map(|b| b.dexterity), None),
            effective.melee,
        );
        if super::screen::painted_width(&compact) <= usize::from(cols) {
            return compact;
        }
        let short = |cur: u8, orig: Option<u8>| match orig.filter(|&o| o != cur) {
            Some(o) => self.paint(if cur > o { MINT } else { DANGER }, cur),
            None => cur.to_string(),
        };
        let bare = format!(
            "  {stamina} {str_label} {} {dex_label} {} {melee_label} {}",
            short(effective.strength, orig.map(|b| b.strength)),
            short(effective.dexterity, orig.map(|b| b.dexterity)),
            effective.melee,
        );
        if super::screen::painted_width(&bare) <= usize::from(cols) {
            return bare;
        }
        let plain = format!(
            "{} {str_label} {} {dex_label} {} {melee_label} {}",
            super::screen::strip_color(&stamina),
            effective.strength,
            effective.dexterity,
            effective.melee,
        );
        format!(
            "  {}",
            fit_name(&plain, usize::from(cols.saturating_sub(2)))
        )
    }

    fn character_overview(
        &self,
        game: &Mission,
        profile: &CharacterProfile,
        controlled: Option<&crt_core::community::ControlledBody>,
        training: &Training,
        causes: Vec<String>,
        width: usize,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let data = game.world.map().catalog();
        let (stats, base) = match controlled {
            Some(body) => (body.stats, None),
            None => (
                game.world.effective_attributes().unwrap_or(profile.stats),
                Some(game.world.base_attributes(profile.stats)),
            ),
        };
        let sex = if profile.female {
            tr("여성", "Female")
        } else {
            tr("남성", "Male")
        };
        let person = if controlled.is_some() {
            tr("동료 몸 조종 중", "Controlling companion").to_owned()
        } else {
            let mut person = format!("{sex}   {} {}", tr("나이", "Age"), profile.age);
            if let Some(height) = game.character_options().and_then(|o| o.height_cm) {
                person.push_str(&format!("   {height} cm"));
            }
            person
        };
        let experience = format!("{} {}", tr("누적 경험치", "Total XP"), training.experience);
        // The causes need the empty rows and the one of the experience.
        let (person, spacer, rest) = if causes.is_empty() {
            let rest = vec![line(&experience), String::new()];
            (person, vec![String::new()], rest)
        } else {
            (format!("{person}   {experience}"), Vec::new(), causes)
        };
        let mut lines = if let Some(body) = controlled {
            vec![
                self.paint(
                    AMBER,
                    line(&format!(
                        "{}   {}",
                        tr("동료", "Companion"),
                        self.language.resident_name(&game.world, &body.name)
                    )),
                ),
                line(&person),
                String::new(),
            ]
        } else {
            let title_text = self
                .language
                .profession_title(&profile.title, profile.female);
            let prof_name =
                self.language
                    .named(data, crt_core::Named::Profession, &profile.profession);
            let scenario_name =
                self.language
                    .named(data, crt_core::Named::Scenario, &profile.scenario);
            let loc_name =
                self.language
                    .named(data, crt_core::Named::StartLocation, &profile.location);
            let prof_line = if game.survivor_name().is_some() {
                format!("{}   {title_text}", tr("직업", "Profession"))
            } else if profile.title == profile.profession || title_text.is_empty() {
                format!("{}   {prof_name}", tr("직업", "Profession"))
            } else if prof_name != title_text && prof_name != profile.profession {
                format!("{}   {title_text} ({prof_name})", tr("직업", "Profession"))
            } else {
                format!("{}   {title_text}", tr("직업", "Profession"))
            };
            vec![
                self.paint(
                    AMBER,
                    line(&match game.survivor_name() {
                        Some(name) => format!("{name}   {prof_line}"),
                        None => prof_line,
                    }),
                ),
                line(&format!("{}   {scenario_name}", tr("시나리오", "Scenario"))),
                line(&format!(
                    "{}   {loc_name}",
                    tr("시나리오 지점", "Scenario site")
                )),
                line(&person),
                String::new(),
            ]
        };
        lines.extend(spacer);
        let stat_entries = [
            (tr("힘", "STR"), stats.strength, base.map(|b| b.strength)),
            (
                tr("민첩", "DEX"),
                stats.dexterity,
                base.map(|b| b.dexterity),
            ),
            (
                tr("지능", "INT"),
                stats.intelligence,
                base.map(|b| b.intelligence),
            ),
            (
                tr("지각", "PER"),
                stats.perception,
                base.map(|b| b.perception),
            ),
        ];
        let stat_plain = stat_entries
            .iter()
            .map(|&(label, cur, orig)| match orig.filter(|&b| b != cur) {
                Some(b) => format!("{label} {cur}({b})"),
                None => format!("{label} {cur}"),
            })
            .collect::<Vec<_>>()
            .join("   ");
        let stat_line = if stat_plain.width() > width {
            self.paint(WATER, line(&stat_plain))
        } else {
            let parts: Vec<String> = stat_entries
                .iter()
                .map(|&(label, cur, orig)| {
                    format!(
                        "{} {}",
                        self.paint(WATER, label),
                        self.paint_stat(cur, orig, Some(WATER)),
                    )
                })
                .collect();
            format!("  {}", parts.join("   "))
        };
        lines.extend([
            stat_line,
            self.paint(
                MINT,
                line(&format!(
                    "{} {:+}   {} {}   {} {}",
                    tr("의욕", "Morale"),
                    training.effective_morale(),
                    tr("집중력", "Focus"),
                    training.focus,
                    tr("학습 시", "Effective"),
                    game.world.effective_focus(),
                )),
            ),
        ]);
        lines.extend(rest);
        let (trait_count, book_count) = controlled.as_ref().map_or(
            (
                survivor_trait_ids(&game.world, profile).len(),
                profile.known_books.len(),
            ),
            |body| (body.traits.len(), 0),
        );
        lines.push(line(&format!(
            "{} {}   {} {}   {} {}",
            tr("기술", "Skills"),
            training.skills.len(),
            tr("특성", "Traits"),
            trait_count,
            tr("알고 있는 책", "Known books"),
            book_count,
        )));
        lines
    }

    /// The causes of the mood, the strongest first. Two share a row, and a
    /// long one takes a whole row. If they need more rows than there are, they
    /// scroll, and then only the name of an item is cut to a column.
    fn morale_causes(&self, session: &Session, width: usize, rows: usize) -> Vec<String> {
        let game = &session.mission;
        let sources = session.mood_causes();
        // A row is two spaces, a column, two spaces and a column. A whole row
        // may also use one column of the right margin.
        let column = width.saturating_sub(2) / 2;
        let full = width + 1;
        let cell = |source: &MoraleSource, item_room: usize| {
            let points = format!("{:>+4} ", source.points);
            let room = item_room.saturating_sub(points.width());
            let name = self.morale_name(game, source, room);
            let tone = if source.points > 0 { MINT } else { DANGER };
            (tone, fit_name(&format!("{points}{name}"), full))
        };
        let pad = |text: &str| " ".repeat((column + 2).saturating_sub(text.width()));
        let layout = |cells: Vec<(_, String)>| {
            let mut lines = Vec::new();
            let mut half: Option<String> = None;
            for (tone, text) in cells {
                if text.width() > column {
                    lines.extend(half.take());
                    lines.push(format!("  {}", self.paint(tone, &text)));
                } else if let Some(mut row) = half.take() {
                    row.push_str(&self.paint(tone, &text));
                    lines.push(row);
                } else {
                    let gap = pad(&text);
                    half = Some(format!("  {}{gap}", self.paint(tone, &text)));
                }
            }
            lines.extend(half.map(|row| row.trim_end().to_owned()));
            lines
        };

        let lines = layout(sources.iter().map(|source| cell(source, full)).collect());
        if lines.len() <= rows {
            return lines;
        }

        // The last place tells what else there is. The list ends where the
        // screen does, and every step of the offset changes it on any screen.
        let count = sources.len();
        let start = session.character_offset.min(count.saturating_sub(1));
        for shown in (0..=count - start).rev() {
            let mut cells: Vec<_> = sources[start..start + shown]
                .iter()
                .map(|source| cell(source, column))
                .collect();
            let text = if start == 0 {
                let more = count - shown;
                let word = self.language.text("외", "and");
                let end = self.language.text("개", " more");
                format!("     {word} {more}{end}  W/S")
            } else {
                format!("     {}–{}/{count}  W/S", start + 1, start + shown)
            };
            cells.push((DIM, text));
            let mut lines = layout(cells);
            if lines.len() <= rows {
                // The lines below stay in place while the list scrolls.
                lines.resize(rows, String::new());
                return lines;
            }
        }
        Vec::new()
    }

    /// The name of a cause in at most `room` columns. The name of an item is
    /// cut first, so that the words about it stay.
    pub(crate) fn morale_name(&self, game: &Mission, source: &MoraleSource, room: usize) -> String {
        let data = game.world.map().catalog();
        let name = self.language.morale(&source.kind, data);
        if !name.contains('%') {
            return name.to_owned();
        }
        let item = match &source.subject {
            MoraleSubject::Item(id) => data
                .item_kind(id)
                .map_or(id.as_str(), |kind| self.item(game, kind).1),
            // BN has no text for an entry that lost its item.
            _ => self.language.text("무언가", "something"),
        };
        let words = name.width().saturating_sub(2);
        let fitted = fit_name(item, room.saturating_sub(words));
        crate::translate::format_printf(name, &[&fitted])
    }

    pub(super) fn character_panel(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let game = &session.mission;
        let profile = game
            .character()
            .expect("character panel requires a survivor");
        let training = game.training().expect("character training");
        let width = usize::from(cols.saturating_sub(4));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let rule = self.paint(DIM, line(&"─".repeat(width.min(64))));
        let page = session.character_page;
        let title = match page {
            0 => tr("개요", "OVERVIEW"),
            1 => tr("기술", "SKILLS"),
            _ => tr("특성", "TRAITS"),
        };
        let mut lines = vec![
            self.paint(
                RUST,
                line(&format!(
                    "{}   {}/3   {title}   {}",
                    tr("캐릭터", "CHARACTER"),
                    page + 1,
                    tr("일시 정지", "PAUSED")
                )),
            ),
            rule.clone(),
        ];
        #[cfg(feature = "lua")]
        if let Some(id) = session.lua_skill_selection() {
            let n = game.world.lua_skills().len();
            lines.push(self.paint(
                MINT,
                line(&format!(
                    "{}/{}   {}   {} {}",
                    session.character_offset + 1,
                    n,
                    self.language.skill(id),
                    tr("레벨", "Level"),
                    training.level(id)
                )),
            ));
            match game.world.lua_skill_info(id) {
                Ok(details) if details.handled => {
                    lines.push(line(&details.widget.join("   ")));
                    let prompt = details
                        .question
                        .as_deref()
                        .or(details.popup.as_deref())
                        .unwrap_or_default();
                    for row in prompt.lines().take(3) {
                        lines.push(line(row));
                    }
                    if details.question.is_some() {
                        lines.push(self.paint(
                            AMBER,
                            line(tr(
                                "Enter / . / Y  경험치 사용 확인",
                                "Enter / . / Y  Confirm XP purchase",
                            )),
                        ));
                    }
                }
                _ => lines.push(line(tr(
                    "이 기술에는 사용할 수 없습니다.",
                    "No action for this skill.",
                ))),
            }
            lines.push(rule);
            lines.push(line(tr(
                "J/K 기술 선택   % 닫기",
                "J/K select skill   % back",
            )));
            return lines;
        }
        let controlled = game.world.controlled_companion();
        let data = game.world.map().catalog();
        if page == 0 {
            // Three frame rows, two headings, three footer rows and the eight
            // other lines of the page.
            let causes = self.morale_causes(session, width, usize::from(rows).saturating_sub(16));
            lines.extend(self.character_overview(
                game,
                profile,
                controlled.as_ref(),
                training,
                causes,
                width,
            ));
            if session.can_upgrade_stat_slot() {
                let pts = game.world.free_stat_points();
                let hint = if self.language.korean() {
                    format!("능력치 강화 {pts}점: 1 근력  2 민첩성  3 지능  4 지각")
                } else {
                    format!("Upgrade points {pts}: 1 STR  2 DEX  3 INT  4 PER")
                };
                lines.push(self.paint(MINT, line(&hint)));
            }
        } else {
            let trait_list: Vec<&str> = match &controlled {
                Some(body) => body.traits.iter().map(String::as_str).collect(),
                None => survivor_trait_ids(&game.world, profile),
            };
            let skills = session.character_skills();
            let count = if page == 1 {
                skills.len()
            } else {
                trait_list.len()
            };
            let start = session.character_offset.min(count.saturating_sub(1));
            // Three frame rows, two headings, one range row and three footer rows.
            let room = usize::from(rows.saturating_sub(9));
            let end = (start + room).min(count);
            let first = if count == 0 { 0 } else { start + 1 };
            let range = format!("{first}–{end}/{count}");
            let heading = if page == 1 {
                let name = format!("{}  {range}", tr("기술", "Skill"));
                let gap = " ".repeat(18_usize.saturating_sub(name.width()));
                format!(
                    "{name}{gap}{}",
                    tr(
                        "레벨     연습 / 다음 레벨",
                        "Level    Practice / Next level"
                    )
                )
            } else {
                format!("{}  {range}", tr("특성", "Traits"))
            };
            lines.push(self.paint(WATER, line(&heading)));
            if count == 0 {
                lines.push(line(if page == 1 {
                    tr("아직 익힌 기술이 없습니다.", "No skills trained yet.")
                } else {
                    tr("특성이 없습니다.", "No traits.")
                }));
            } else if page == 1 {
                for id in skills.into_iter().skip(start).take(room) {
                    let level = game.world.bio_cqb_skill(id, training.level(id));
                    let value = match skill_rating(&game.world, id) {
                        Some(rating) => format!("{rating}/{level}"),
                        None => level.to_string(),
                    };
                    let name = fit_name(self.language.skill(id), 18);
                    let gap =
                        " ".repeat(23_usize.saturating_sub(name.width() + value.len()).max(1));
                    let practice = training.practice.get(id).copied().unwrap_or_default();
                    let progress = if !training.is_training(id) {
                        tr("훈련 중지", "Training off").into()
                    } else if level >= 10 {
                        tr("최고 레벨", "Max level").into()
                    } else {
                        format!("{practice}/{}", training.required(id))
                    };
                    lines.push(self.paint(
                        if practice == 0 { PALE } else { MINT },
                        line(&format!("{name}{gap}{value}    {progress}")),
                    ));
                }
            } else {
                for id in trait_list.iter().skip(start).take(room) {
                    let trait_name = self.language.mutation_name(data, id);
                    lines.push(self.paint(trait_color(data, id), line(&format!("• {trait_name}"))));
                }
            }
        }
        lines.extend([
            rule,
            self.paint(
                AMBER,
                line(if page == 0 {
                    tr("[ 특성   ] 기술", "[ Traits   ] Skills")
                } else {
                    tr(
                        "[ ] 페이지   W/S 또는 K/J 스크롤",
                        "[ ] pages   W/S or K/J scroll",
                    )
                }),
            ),
            line(tr(
                "% / Esc 닫기   P 저장   R 재시작   Q 종료",
                "% / Esc back   P save   R restart   Q quit",
            )),
        ]);
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: `Language::skill` localizes Arcana (`magic`) and Spellcraft
    /// (`spellcraft`) instead of leaking raw lowercase internal IDs (#518).
    /// Why: Arcana_BN (`lang/ko.po:2644`) defines `신비학`/`Arcana` and
    /// MagicalNights defines `Spellcraft`.
    /// How: assert KO and EN outputs alongside an existing vanilla skill.
    #[test]
    fn mod_magic_skills_have_display_names() {
        assert_eq!(Language::Ko.skill("magic"), "신비학");
        assert_eq!(Language::En.skill("magic"), "Arcana");
        assert_eq!(Language::Ko.skill("spellcraft"), "주문 제작");
        assert_eq!(Language::En.skill("spellcraft"), "Spellcraft");
    }
}
