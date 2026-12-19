//! The first page describes the resolved survivor. The other two lists
//! scroll by entries, so a resize can show more rows without losing the top one.

use crt_core::character::{CharacterProfile, Training};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, Language, View, AMBER, DIM, MINT, PALE, RUST, WATER};
use crate::controls::Session;

impl Language {
    pub(crate) fn skill(self, id: &str) -> &str {
        match id {
            "barter" => self.text("거래", "Bartering"),
            "speech" => self.text("화술", "Speaking"),
            "computer" => self.text("컴퓨터", "Computers"),
            "firstaid" => self.text("응급처치", "First Aid"),
            "mechanics" => self.text("기계공학", "Mechanics"),
            "traps" => self.text("함정", "Trapping"),
            "driving" => self.text("운전", "Driving"),
            "swimming" => self.text("운동", "Athletics"),
            "fabrication" => self.text("제작", "Fabrication"),
            "cooking" => self.text("요리", "Cooking"),
            "tailor" => self.text("재봉", "Tailoring"),
            "survival" => self.text("생존", "Survival"),
            "electronics" => self.text("전자공학", "Electronics"),
            "archery" => self.text("궁술", "Archery"),
            "gun" => self.text("사격술", "Marksmanship"),
            "launcher" => self.text("발사기", "Launchers"),
            "pistol" => self.text("권총", "Handguns"),
            "rifle" => self.text("소총", "Rifles"),
            "shotgun" => self.text("산탄총", "Shotguns"),
            "smg" => self.text("기관단총", "Submachine Guns"),
            "throw" => self.text("투척", "Throwing"),
            "melee" => self.text("근접 전투", "Melee"),
            "bashing" => self.text("타격 무기", "Bashing Weapons"),
            "cutting" => self.text("절단 무기", "Cutting Weapons"),
            "dodge" => self.text("회피", "Dodging"),
            "stabbing" => self.text("관통 무기", "Piercing Weapons"),
            "unarmed" => self.text("맨손 격투", "Unarmed Combat"),
            "weapon" => self.text("무기", "Weapon"),
            _ => id,
        }
    }
}

impl View {
    fn character_overview(
        &self,
        profile: &CharacterProfile,
        training: &Training,
        width: usize,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let stats = profile.stats;
        let sex = if profile.female {
            tr("여성", "Female")
        } else {
            tr("남성", "Male")
        };
        vec![
            self.paint(
                AMBER,
                line(&format!("{}   {}", tr("직업", "Profession"), profile.title)),
            ),
            line(&format!(
                "{}   {}",
                tr("직업 ID", "Profession ID"),
                profile.profession
            )),
            line(&format!(
                "{}   {}",
                tr("시나리오", "Scenario"),
                profile.scenario
            )),
            line(&format!(
                "{}   {}",
                tr("시나리오 지점", "Scenario site"),
                profile.location
            )),
            line(&format!("{sex}   {} {}", tr("나이", "Age"), profile.age)),
            String::new(),
            self.paint(
                WATER,
                line(&format!(
                    "{} {}   {} {}   {} {}   {} {}",
                    tr("힘", "STR"),
                    stats.strength,
                    tr("민첩", "DEX"),
                    stats.dexterity,
                    tr("지능", "INT"),
                    stats.intelligence,
                    tr("지각", "PER"),
                    stats.perception,
                )),
            ),
            self.paint(
                MINT,
                line(&format!(
                    "{} {:+}   {} {}   {} {}",
                    tr("사기", "Morale"),
                    training.effective_morale(),
                    tr("집중력", "Focus"),
                    training.focus,
                    tr("학습 시", "Effective"),
                    training.effective_focus(),
                )),
            ),
            line(&format!(
                "{} {}",
                tr("누적 경험치", "Total XP"),
                training.experience
            )),
            String::new(),
            line(&format!(
                "{} {}   {} {}   {} {}",
                tr("기술", "Skills"),
                training.skills.len(),
                tr("특성", "Traits"),
                profile.traits.len(),
                tr("알고 있는 책", "Known books"),
                profile.known_books.len(),
            )),
        ]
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
        if page == 0 {
            lines.extend(self.character_overview(profile, training, width));
        } else {
            let count = if page == 1 {
                training.skills.len()
            } else {
                profile.traits.len()
            };
            let start = session.character_offset.min(count.saturating_sub(1));
            // Three frame rows, two headings, one range row and three footer rows.
            let room = usize::from(rows.saturating_sub(9));
            let end = (start + room).min(count);
            let first = if count == 0 { 0 } else { start + 1 };
            let range = format!("{first}–{end}/{count}");
            let heading = if page == 1 {
                let name = format!("{}  {range}", tr("기술명", "Skill"));
                let gap = " ".repeat(18_usize.saturating_sub(name.width()));
                format!(
                    "{name}{gap}{}",
                    tr(
                        "레벨     연습 / 다음 레벨",
                        "Level    Practice / Next level"
                    )
                )
            } else {
                format!("{}  {range}", tr("보유 특성 ID", "Trait ID"))
            };
            lines.push(self.paint(WATER, line(&heading)));
            if count == 0 {
                lines.push(line(if page == 1 {
                    tr("아직 익힌 기술이 없습니다.", "No skills trained yet.")
                } else {
                    tr("특성이 없습니다.", "No traits.")
                }));
            } else if page == 1 {
                for (id, level) in training.skills.iter().skip(start).take(room) {
                    let name = fit_name(self.language.skill(id), 18);
                    let gap = " ".repeat(20 - name.width());
                    let practice = training.practice.get(id).copied().unwrap_or_default();
                    let progress = if *level >= 10 {
                        tr("최고 레벨", "Max level").into()
                    } else {
                        format!("{practice}/{}", training.required(id))
                    };
                    lines.push(self.paint(
                        if practice == 0 { PALE } else { MINT },
                        line(&format!("{name}{gap}{level:>3}    {progress}")),
                    ));
                }
            } else {
                for id in profile.traits.iter().skip(start).take(room) {
                    lines.push(line(&format!("• {id}")));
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
