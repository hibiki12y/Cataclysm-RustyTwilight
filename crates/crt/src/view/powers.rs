//! Inspect mutations, physical implants and lessons. All cast numbers come
//! from the same target-specific preview used by the simulation.

use super::{fit_name, seconds, Language, Place, View, AMBER, DANGER, DIM, MINT, WATER};
use crate::{
    controls::{BookLesson, PowersMenu, PowersPage, Session},
    mission::Mission,
};
use crt_core::{Injection, Mutagen, MutationAction, SpellEnergy, SpellShape};
use unicode_width::UnicodeWidthStr;

mod body;

fn skill_practice_off(world: &crt_core::World, spell: &str) -> bool {
    world
        .map()
        .catalog()
        .spell(spell)
        .and_then(|s| s.rules.as_ref())
        .is_some_and(|rules| {
            world
                .training()
                .is_some_and(|t| !t.is_training(&rules.skill))
        })
}

/// List each name once, with the number of times it came up.
fn tally(names: &[String]) -> String {
    let mut counts: Vec<(&str, usize)> = Vec::new();
    for name in names {
        match counts.iter_mut().find(|(seen, _)| *seen == name.as_str()) {
            Some((_, count)) => *count += 1,
            None => counts.push((name, 1)),
        }
    }
    let rows = counts.into_iter().map(|(name, count)| match count {
        1 => name.to_owned(),
        _ => format!("{name} ×{count}"),
    });
    rows.collect::<Vec<_>>().join(", ")
}

/// Whether the mutation has natural armor, an attack or a burden.
fn shapes_body(m: &crt_core::Mutation) -> bool {
    let t = &m.traits;
    !t.armor.is_empty()
        || !t.attacks.is_empty()
        || !t.encumbrance_always.is_empty()
        || !t.encumbrance_covered.is_empty()
}

impl Language {
    fn power_page(self, page: PowersPage) -> &'static str {
        use PowersPage::*;
        match page {
            Mutations => self.text("변이", "Mutations"),
            Abilities => self.text("능동 변이", "Abilities"),
            Purify => self.text("선택 정화", "Selective purification"),
            Doses => self.text("유발제·정화제", "Doses"),
            Implants => self.text("바이오닉", "Bionics"),
            Install => self.text("모듈 설치", "Install CBM"),
            Fuel => self.text("연료 충전", "Refuel"),
            Remove => self.text("모듈 제거", "Remove CBM"),
            Sterilize => self.text("회수 모듈 멸균", "Sterilize CBM"),
            Grid => self.text("전력망 충전", "Grid charging"),
            Spells => self.text("주문", "Spells"),
            Books => self.text("주문 교재", "Spellbooks"),
        }
    }

    fn practice_time(self, duration: crt_core::SpellPracticeDuration) -> &'static str {
        use crt_core::SpellPracticeDuration::*;
        match duration {
            HalfHour => self.text("30분", "30 min"),
            OneHour => self.text("1시간", "1 hour"),
            TwoHours => self.text("2시간", "2 hours"),
            FourHours => self.text("4시간", "4 hours"),
            EightHours => self.text("8시간", "8 hours"),
            UntilLevel => self.text("다음 주문 레벨까지", "Until the next spell level"),
        }
    }

    /// Name a status that a spell can cause. The words for a fall, a stun and
    /// blindness are those of the tactics page.
    pub(super) fn spell_status(self, id: &str) -> &str {
        use crt_core::CombatCondition::{Dazed, Downed};
        match id {
            "downed" => self.combat_condition(Downed),
            "stunned" => self.combat_condition(Dazed),
            "blind" => self.text("눈멂", "Blind"),
            "corroding" => self.text("부식", "Corroding"),
            "magic_slowed" => self.text("감속됨", "Slowed"),
            "entangled" => self.text("초목의 손아귀", "Vegetative Grasp"),
            "root_impale" => self.text("관통하는 뿌리", "Root Impale"),
            "effect_ethereal_grasp" => self.text("붙들어매는 영체", "Ethereal Hold"),
            "biomancer_dart_venom" => self.text("바이오맨서 맹독", "Biomantic Venom"),
            "haste" => self.text("가속됨", "Hasted"),
            "synaptic_stim" => self.text("시냅스 자극", "Synaptic Stimulation"),
            "bless" => self.text("축복받음", "Blessed"),
            "invisibility" => self.text("투명화", "Invisibility"),
            "dark_sight" => self.text("어둠의 시야", "Dark Sight"),
            "ward_cold" => self.text("냉기 방호", "Ward Against Ice"),
            "ward_fire" => self.text("화염 방호", "Ward Against Fire"),
            "ward_acid" => self.text("강산 방호", "Ward Against Acid"),
            "ward_lightning" => self.text("전격 방호", "Ward Against Lightning"),
            "ogres_strength" => self.text("오우거의 힘", "Ogre's Strength"),
            "cats_grace" => self.text("고양이의 우아함", "Cat's Grace"),
            "eagles_sight" => self.text("독수리의 시야", "Eagle's Sight"),
            "foxs_cunning" => self.text("여우의 교활함", "Fox's Cunning"),
            "bio_boost" => self.text("기괴한 강화", "Grotesque Enhancement"),
            "blademaster_repose" => self.text("검귀의 평온", "Blademaster's Repose"),
            "mana_fatigue" => self.text("마나 피로", "Mana Fatigue"),
            "bio_weave" => self.text("응고의 바느질", "Coagulant Weave"),
            "adventure_cure" => self.text("모험가의 해독", "Adventurer's Cure"),
            "biomancer_visceral_side_effects" => self.text("생체 과로", "Visceral Overexertion"),
            _ => id,
        }
    }

    fn energy(self, energy: SpellEnergy) -> &'static str {
        match energy {
            SpellEnergy::Mana => self.text("마나", "Mana"),
            SpellEnergy::Stamina => self.text("지구력", "Stamina"),
            SpellEnergy::Bionic => "kJ",
            SpellEnergy::Health => "HP",
            SpellEnergy::Fatigue => self.text("피로", "Fatigue"),
            SpellEnergy::Pain => self.text("고통", "Pain"),
            SpellEnergy::None => self.text("무료", "Free"),
        }
    }
}

/// Why the last choice did nothing.
pub(super) fn blocked_text(reason: Option<&str>, language: Language) -> &'static str {
    let tr = |ko, en| language.text(ko, en);
    match reason {
        Some("fuel_saving") => tr(
            "연료를 쓰지 않는 바이오닉은 연료 절약 모드를 전환할 수 없습니다.",
            "You can't toggle fuel saving mode on a non-fueled CBM.",
        ),
        Some("auto_start") => tr(
            "연료를 쓰지 않는 바이오닉은 자동 시동 모드를 전환할 수 없습니다.",
            "You can't toggle auto start mode on a non-fueled CBM.",
        ),
        Some("passive") => tr(
            "사용할 수 없습니다. 패시브 모듈입니다. 시간은 흐르지 않았습니다.",
            "Action unavailable. Passive implant. No time spent.",
        ),
        Some("power") => tr(
            "사용할 수 없습니다. 전력이 부족합니다. 시간은 흐르지 않았습니다.",
            "Action unavailable. Not enough power. No time spent.",
        ),
        Some("target") => tr(
            "사용할 수 없습니다. 유효한 대상이 없습니다. 시간은 흐르지 않았습니다.",
            "Action unavailable. No valid target. No time spent.",
        ),
        _ => tr(
            "사용할 수 없습니다. 시간은 흐르지 않았습니다.",
            "Action unavailable. No time spent.",
        ),
    }
}

impl View {
    pub(super) fn powers_feedback(
        &self,
        game: &Mission,
        place: impl Into<Place>,
    ) -> Option<String> {
        use PowersPage::*;
        let place = place.into();
        let width = place.width();
        let tr = |ko, en| self.language.text(ko, en);
        let study = game.world.pending_spell_study();
        if let Some(study) = study.as_ref().filter(|_| place != Place::Log) {
            let hint = if study.practice.is_some() {
                tr(
                    "0 M E  시간이 흐르기 전 연습 계속",
                    "0 M E  Resume practice before time passes",
                )
            } else {
                tr(
                    "0 M E  시간이 흐르기 전 이어 읽기",
                    "0 M E  Resume before time passes",
                )
            };
            let data = game.world.map().catalog();
            return Some(fit_name(
                &format!("{hint}  {}", self.language.spell_name(data, study.spell)),
                width,
            ));
        }
        let r = game.campaign.as_ref()?.powers_report.as_ref()?;
        let data = game.world.map().catalog();
        let text = match r.action {
            Spells if !r.complete => tr("집중 실패", "Lost concentration").into(),
            Books if r.experience.is_some() && r.complete => {
                tr("주문 연습", "Practiced spell").into()
            }
            _ if !r.complete => tr("작업 중단", "Interrupted").to_owned(),
            Abilities => match r.units {
                0 => tr("변이 끔", "Ability off"),
                1 => tr("변이 켬", "Ability on"),
                _ => tr("변이 사용", "Ability used"),
            }
            .into(),
            Purify => format!(
                "{} {}",
                tr("정화 완료", "Purified"),
                self.language
                    .mutation_name(data, game.world.last_purified()?)
            ),
            Doses if game.world.mutation_progression() => {
                format!("{} {}", tr("투여 후 변이 수", "Traits after dose"), r.units)
            }
            Doses => format!("{} {}", tr("섭취 후 변이 수", "Traits after dose"), r.units),
            Implants if r.units == 2 => tr("혈액 정화 완료", "Blood filtered").into(),
            Implants if r.units == 3 => {
                format!("{} +{}", tr("깨끗한 물", "Clean water"), r.hits)
            }
            Implants if r.units == 4 => tr("모듈 발동", "Implant used").into(),
            Implants if r.units == 5 => tr("내장 총 조준", "Built-in gun aimed").into(),
            Implants if r.blood_analysis() => tr("혈액 분석 완료", "Blood analyzed").into(),
            Implants if r.units > 0 => tr("모듈 활성화", "Implant active").into(),
            Implants => tr("모듈 비활성화", "Implant off").into(),
            Install | Remove if game.world.surgery_enabled() => {
                let op = game.world.last_surgery()?;
                if op.success && op.removal {
                    tr(
                        "제거 완료 · 회수품은 바닥에 있음",
                        "Removed · item on ground",
                    )
                    .into()
                } else if op.success {
                    tr("모듈 설치 완료", "CBM installed").into()
                } else if let Some(fault) = &op.fault {
                    format!(
                        "{} {}",
                        tr("설치 후 고장", "Installed with fault"),
                        self.language.bionic_name(data, fault)
                    )
                } else {
                    let status = if op.removal {
                        tr("제거 실패", "Removal failed")
                    } else {
                        tr("설치 중 부상", "Installed with injury")
                    };
                    format!("{status}  -{} HP", op.damage)
                }
            }
            Install => tr("모듈 설치 완료", "CBM installed").into(),
            Remove => return None,
            Sterilize => tr("모듈 멸균 완료", "CBM sterilized").into(),
            Fuel if game.world.implant_fuel().is_some() => {
                format!("{} ×{}", tr("체내 연료 저장", "Stored fuel"), r.units)
            }
            Fuel if r.fuel_j.is_some() => format!("{} +{} J", tr("충전", "Charged"), r.fuel_j?),
            Fuel | Grid => format!("{} +{} kJ", tr("충전", "Charged"), r.units),
            // The name of the drawn spell says more than two zeros.
            Spells if !r.drawn.is_empty() && r.hits == 0 && r.units == 0 && r.healed == 0 => {
                String::new()
            }
            Spells if r.healed != 0 => format!("{} +{} HP", tr("치유", "Healed"), r.healed),
            Spells => format!(
                "{} {}  {} {}",
                tr("명중", "Hits"),
                r.hits,
                tr("피해량", "Damage"),
                r.units
            ),
            Books => tr("주문 습득", "Spell learned").into(),
            #[cfg(feature = "lua")]
            Mutations if game.world.has_lua_haircut() => {
                tr("외형 변경 완료", "Appearance updated").into()
            }
            Mutations => return None,
        };
        let mut message = text;
        // On the screen the hint above names the spell.
        if let Some(study) = study.filter(|_| r.action == Books) {
            message.push_str(&format!(
                "  {}",
                self.language.spell_name(data, study.spell)
            ));
        }
        if let Some(n) = r.self_damage {
            message.push_str(&format!("  -{n} HP"))
        }
        if let Some(n) = r.experience {
            message.push_str(&format!("  +{n} XP"))
        }
        message.push_str(&format!("  {}s", seconds(r.moves)));
        if !r.drawn.is_empty() {
            // A long name gives way to the numbers behind it.
            let numbers = message.trim_start();
            let room = width.saturating_sub(numbers.width() + 2);
            let translated: Vec<String> = r
                .drawn
                .iter()
                .map(|id| self.language.spell_name(data, id).to_owned())
                .collect();
            let names = tally(&translated);
            let label = format!("{} {names}", tr("추첨", "Drew"));
            let label = if label.width() > room { names } else { label };
            message = format!("{}  {numbers}", fit_name(&label, room));
        }
        Some(fit_name(&message, width))
    }

    pub(super) fn powers_panel(&self, s: &Session, cols: u16, rows: u16) -> Vec<String> {
        use PowersPage::*;
        let game = &s.mission;
        let w = &game.world;
        let data = w.map().catalog();
        let own = |it: &crt_core::ItemInstance| self.instance_name(game, *it);
        let menu = s.powers;
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.saturating_sub(3));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let mut lines = vec![
            self.paint(
                AMBER,
                line(&format!(
                    "{} / {}    {}",
                    tr("능력", "POWERS"),
                    self.language.power_page(menu.page),
                    tr("일시 정지", "PAUSED")
                )),
            ),
            line(if w.implant_fuel().is_some() {
                tr(
                    "B 생체  I 설치  X 제거  Z 멸균  F 연료  G 전력  [ ]",
                    "B CBM I add X cut Z sterilize F fuel G grid [ ]",
                )
            } else if w.smart_purification_enabled() {
                tr(
                    "V 변이 A 능동 D 투약 Y 선택 정화 B/I/F S/M [ ]",
                    "V traits A abil D doses Y purify B/I/F S/M [ ]",
                )
            } else if w.mutation_powers_enabled() {
                tr(
                    "V 변이  A 능동  D 투약  B/I/F 생체  S/M 마법  [ ] 탭",
                    "V traits A abil D doses B/I/F CBM S/M magic [ ] tabs",
                )
            } else if w.surgery_enabled() && w.magic_enabled() {
                tr(
                    "V 변이 D 섭취 B 생체 I 설치 X 제거 F 연료 G 전력 S/M",
                    "V/D traits B CBM I add X cut F fuel G grid S/M magic",
                )
            } else if w.surgery_enabled() {
                tr(
                    "V 변이 D 섭취 B 생체 I 설치 X 제거 F 연료 G 전력",
                    "V traits D dose B CBM I add X remove F fuel G grid",
                )
            } else if w.magic_enabled() {
                tr(
                    "V 변이 D 섭취 B 생체 I 설치 F 충전 S 주문 M 교재",
                    "V traits D dose B CBMs I add F fuel S cast M book",
                )
            } else {
                tr(
                    "V 변이 D 섭취 B 생체 I 설치 F 충전",
                    "V traits D dose B CBMs I add F fuel",
                )
            }),
            self.paint(
                MINT,
                line(&{
                    let mut parts = Vec::new();
                    if w.bionic_capacity_j() > 0 {
                        parts.push(format!(
                            "{} {}/{} J",
                            tr("전력", "Power"),
                            w.bionic_power_j(),
                            w.bionic_capacity_j()
                        ));
                    }
                    if w.magic_enabled() {
                        parts.push(format!(
                            "{} {}/{}",
                            tr("마나", "Mana"),
                            w.mana(),
                            w.max_mana()
                        ));
                    }
                    parts.join("   ")
                }),
            ),
        ];
        let mut entries = Vec::new();
        let mut details = Vec::new();
        let mut class_bonus = false;
        let help = match menu.page {
            #[cfg(feature = "lua")]
            Mutations if menu.device.is_some() => {
                if let Ok((title, rows, description)) =
                    menu.device.expect("checked").preview(w, menu.index)
                {
                    lines[1] = line(&title);
                    entries = rows;
                    if title == "=== [System] Database Entry ===" {
                        lines.truncate(1);
                        lines.push(self.paint(
                            AMBER,
                            line(tr(
                                "시스템 안내 · IB-73758-R",
                                "About the System · IB-73758-R",
                            )),
                        ));
                        for (ko, en) in [
                            (
                                "10레벨에 상위 직업이 열립니다.",
                                "Prestige classes unlock at level 10.",
                            ),
                            (
                                "2레벨마다 능력치 포인트 1점을 얻습니다.",
                                "Gain one stat point every 2 levels.",
                            ),
                            (
                                "5레벨마다 특성 슬롯이 하나 늘어납니다.",
                                "Gain one trait slot every 5 levels.",
                            ),
                            (
                                "약 25점 가치로 후반에 더 강해집니다.",
                                "Worth about 25 points, stronger later on.",
                            ),
                            (
                                "Stats through Kills와 함께 쓰지 마세요.",
                                "Avoid combining with Stats through Kills.",
                            ),
                        ] {
                            lines.push(line(self.language.text(ko, en)));
                        }
                        lines.push(self.paint(MINT, line(tr("상위 직업 경로", "Prestige paths"))));
                        for (ko, en) in [
                            "전사 → 광전사 / 수호자",
                            "마법사 → 신비술사 / 학자",
                            "도적 → 곡예사 / 암살자",
                            "정찰병 → 레인저 / 장인",
                        ]
                        .into_iter()
                        .zip(description.lines().filter(|s| s.contains('→')))
                        {
                            lines.push(line(self.language.text(ko, en)));
                        }
                        lines.push(self.paint(
                            AMBER,
                            line(tr(
                                "> 1   ← 뒤로   . 선택   0 취소",
                                "> 1   ← Back   . select   0 cancel",
                            )),
                        ));
                        lines.push(line(tr(
                            "P 저장   R 재시작   Q 종료",
                            "P save   R restart   Q quit",
                        )));
                        return lines;
                    } else if title == "=== [System] Information ===" {
                        lines[1] = line(tr("시스템 도움말", "System information"));
                        for (entry, ko) in
                            entries
                                .iter_mut()
                                .zip(["시스템 안내", "레벨 스케일링 조정", "← 뒤로"])
                        {
                            *entry = self.language.text(ko, entry).to_owned();
                        }
                        if let Some(scale) = w.lua_rpg().and_then(|r| r.level_scaling) {
                            details
                                .push(format!("{}  {scale}%", tr("현재 배율", "Current scaling")));
                        }
                    } else if title == "=== Adjust Level Scaling ===" {
                        let scale = w.lua_rpg().and_then(|r| r.level_scaling).unwrap_or(100);
                        lines[1] = line(&format!(
                            "{}  {scale}%",
                            tr("레벨 스케일링 조정", "Adjust Level Scaling")
                        ));
                        for (entry, ko) in entries.iter_mut().zip([
                            "0% (끄기)",
                            "50% (절반)",
                            "100% (기본)",
                            "← 뒤로",
                        ]) {
                            let mark = if entry.starts_with("✓ ") {
                                "✓ "
                            } else {
                                ""
                            };
                            *entry = format!(
                                "{mark}{}",
                                self.language.text(ko, entry.trim_start_matches("✓ "))
                            );
                        }
                        details.push(
                            tr(
                                "직업 보너스와 5분마다 받는 효과에 적용",
                                "Affects class bonuses and 5-minute effects.",
                            )
                            .into(),
                        );
                        details.push(
                            tr(
                                "직접 배분한 능력치와 고정 효과는 유지",
                                "Assigned stats and fixed effects stay unchanged.",
                            )
                            .into(),
                        );
                        details.push(
                            tr(
                                "흡혈 특성은 0%에서도 최소 1 HP 회복",
                                "Vampiric still heals at least 1 HP at 0%.",
                            )
                            .into(),
                        );
                    } else if title.starts_with("=== Select Trait (") {
                        if let Some(r) = w.lua_rpg() {
                            lines[1] = line(&format!(
                                "{}  {}/{}",
                                tr("특성 선택", "Select Trait"),
                                r.selected_traits().count(),
                                r.slots
                            ));
                        }
                        if entries
                            .get(menu.index)
                            .is_some_and(|s| s.starts_with("✖ Reset Traits"))
                        {
                            details.push(
                                tr(
                                    "모든 특성 초기화 · 슬롯 유지",
                                    "Reset all traits and keep slots",
                                )
                                .into(),
                            );
                            details.push(
                                tr(
                                    "영혼 손상 72시간 · 모든 능력치 -4, 속도 -25",
                                    "Damaged soul for 72h, stats -4, speed -25",
                                )
                                .into(),
                            );
                        } else {
                            let mut row = String::new();
                            for word in description.split_whitespace() {
                                if !row.is_empty()
                                    && UnicodeWidthStr::width(row.as_str())
                                        + 1
                                        + UnicodeWidthStr::width(word)
                                        > width
                                {
                                    details.push(std::mem::take(&mut row));
                                }
                                if !row.is_empty() {
                                    row.push(' ');
                                }
                                row.push_str(word);
                            }
                            if !row.is_empty() {
                                details.push(row);
                            }
                        }
                    } else if title.starts_with("[System]") {
                        if let Some(r) = w.lua_rpg() {
                            for entry in &mut entries {
                                if entry == "Help" {
                                    *entry = format!(
                                        "{}  ·  {}%",
                                        tr("도움말 및 배율 설정", "Help and level scaling"),
                                        r.level_scaling.unwrap_or(100)
                                    );
                                } else if entry.starts_with("Assign Traits (")
                                    || entry == "Manage Traits"
                                {
                                    *entry = format!(
                                        "{}  {}/{}",
                                        tr("특성 설정", "Manage Traits"),
                                        r.selected_traits().count(),
                                        r.slots
                                    );
                                }
                            }
                        }
                    }
                    if title == "=== Select Class ===" {
                        for entry in &mut entries {
                            if entry == "✖ Abandon class" {
                                *entry = tr(
                                    "✖ 직업 포기 (72시간 페널티)",
                                    "✖ Abandon class (72h penalty)",
                                )
                                .into();
                            }
                        }
                        if w.lua_rpg().is_some_and(|r| r.class.is_some()) {
                            details.push(
                                tr(
                                    "포기 시 모든 능력치 -4, 속도 -25",
                                    "Abandoning costs 4 of each stat and 25 speed",
                                )
                                .into(),
                            );
                            details.push(format!(
                                "{}  {}s",
                                tr(
                                    "의욕 -20, 고통 증가  행동 시간",
                                    "Morale -20, pain rises  Action"
                                ),
                                seconds(u64::from(w.elapsed_cost(100)))
                            ));
                        }
                    }
                    if w.damaged_soul_remaining() > 0 {
                        details.push(format!(
                            "{}  {}s",
                            tr("영혼 손상 회복까지", "Damaged soul heals in"),
                            seconds(w.damaged_soul_remaining())
                        ));
                    }
                }
                tr(
                    ". 장치 사용 또는 항목 선택",
                    ". use device or select option",
                )
            }
            #[cfg(feature = "lua")]
            Mutations if menu.hair.is_some() => {
                let hair = menu.hair.expect("checked");
                if let Ok((title, rows)) = hair.rows(w) {
                    lines[1] = line(&title);
                    entries = rows;
                }
                if hair.kind.is_some() {
                    details.push(format!(
                        "{} {}s",
                        tr("소요 시간", "Duration"),
                        seconds(w.elapsed_cost(18_000).into())
                    ));
                    tr(". 외형 변경", ". change appearance")
                } else {
                    tr(". 도구 또는 항목 선택", ". select tool or category")
                }
            }
            Mutations => {
                #[cfg(feature = "lua")]
                if let Some(enabled) = w.lua_civilian_pulping() {
                    details.push(
                        if enabled {
                            tr("C 민간인 시체 처리 끄기", "C disable civilian pulping")
                        } else {
                            tr("C 민간인 시체 처리 켜기", "C enable civilian pulping")
                        }
                        .into(),
                    );
                }
                #[cfg(feature = "lua")]
                if w.has_lua_devices() {
                    details.push(tr("U Lua 장치 사용", "U use Lua device").into());
                }
                #[cfg(feature = "lua")]
                if w.has_lua_haircut() {
                    details.push(tr("H 이발 도구 사용", "H use haircut tool").into());
                }
                if w.mutation_progression() {
                    if let Some((id, tier)) = w.mutation_threshold() {
                        let cat = self.language.mutation_category_name(data, id);
                        details.push(format!("{} {cat} · {tier}", tr("임계점", "Threshold")));
                    } else {
                        let scores = w.mutation_scores();
                        let high = scores.iter().max_by_key(|(_, score)| *score);
                        details.push(format!(
                            "{} {}  (>50)",
                            tr("최고 계열", "Top category"),
                            high.map_or_else(
                                || "—".into(),
                                |(id, score)| format!(
                                    "{} {score}",
                                    self.language.mutation_category_name(data, id)
                                )
                            )
                        ));
                    }
                }
                for (i, m) in w.mutations().enumerate() {
                    let kind = if m.threshold {
                        tr("임계점", "Threshold")
                    } else if w.mutation_powers_enabled() && m.power.is_some() {
                        tr("A 능동 변이", "A ability")
                    } else if m.supported()
                        || w.mutation_progression() && m.progression_supported()
                        || w.natural_body() && shapes_body(m)
                    {
                        tr("효과 적용", "Effective")
                    } else {
                        tr("특성", "Trait")
                    };
                    let label = self.language.mutation_name(data, &m.id);
                    entries.push(format!("{label}   {kind}"));
                    if i == menu.index {
                        if let Some(desc) = self.language.mutation_desc(data, &m.id) {
                            details.push(desc);
                        }
                    }
                }
                let e = w.mutation_effects();
                details.push(format!(
                    "{} ×{:.2}  {} ×{:.2}  {} ×{:.2}",
                    tr("속도", "Speed"),
                    e.speed_modifier,
                    tr("이동", "Move"),
                    e.movecost_modifier,
                    tr("공격", "Attack"),
                    e.attackcost_modifier
                ));
                details.push(format!(
                    "{} +{:.1}  {} {:+.1}  {} ×{:.2}",
                    tr("야시", "Night"),
                    e.night_vision_range,
                    tr("회피", "Dodge"),
                    e.dodge_modifier,
                    tr("운반", "Carry"),
                    e.weight_capacity_modifier
                ));
                tr(
                    "변이 효과는 자동 적용됩니다. D 투약",
                    "Traits apply automatically. D for doses",
                )
            }
            Abilities => {
                for (i, (id, power)) in w.mutation_powers().enumerate() {
                    let on = w.mutation_powered(id);
                    let label = if !power.toggle() {
                        tr("사용", "Use")
                    } else if on {
                        tr("켬", "On")
                    } else {
                        tr("끔", "Off")
                    };
                    let mut_name = self.language.mutation_name(data, id);
                    entries.push(format!("{label}  {mut_name}"));
                    if i != menu.index {
                        continue;
                    }
                    let effect = match &power.action {
                        MutationAction::Light(n) => format!("{} {n}", tr("발광", "Light")),
                        MutationAction::Wings(rate) => format!(
                            "{} ×{rate:.2}   {} 60",
                            tr("이동 포인트", "Move cost"),
                            tr("소음", "Noise")
                        ),
                        MutationAction::Shell {
                            bash, cut, bullet, ..
                        } => {
                            // With the natural body the armor of the shell
                            // is always there and the switch gives none.
                            if w.natural_body() {
                                tr("움직일 수 없음", "Immobilizes").into()
                            } else {
                                format!(
                                    "{} {bash}/{cut}/{bullet} · {}",
                                    tr("방어", "Armor"),
                                    tr("움직일 수 없음", "Immobilizes")
                                )
                            }
                        }
                        MutationAction::Web => {
                            tr("밟은 칸에 거미줄을 칩니다.", "Spin webs to slow pursuers.").into()
                        }
                        MutationAction::Produce(item) => format!(
                            "{} {}",
                            tr("생성", "Create"),
                            self.language.item_name_by_id(data, item)
                        ),
                        MutationAction::Bloom => tr(
                            "반경 2칸에 균류 안개를 만듭니다.",
                            "Release fungal haze within 2 tiles.",
                        )
                        .into(),
                        MutationAction::Vomit => tr(
                            "위 내용물을 비우고 식중독을 줄입니다.",
                            "Empty stomach and reduce food poisoning.",
                        )
                        .into(),
                        MutationAction::Thermal => tr(
                            "체온을 조절해 열기를 식힙니다.",
                            "Regulate body temperature against heat.",
                        )
                        .into(),
                    };
                    details.push(effect);
                    let c = &power.cost;
                    let mut costs = Vec::new();
                    if c.hunger {
                        let kcal = if on {
                            power.upkeep_kcal()
                        } else {
                            power.kcal()
                        };
                        costs.push(format!("-{kcal} kcal"))
                    }
                    if c.thirst {
                        costs.push(format!("{} +{}", tr("갈증", "Thirst"), c.cost))
                    }
                    if c.fatigue {
                        costs.push(format!("{} +{}", tr("피로", "Fatigue"), c.cost))
                    }
                    if c.stamina {
                        costs.push(format!("{} -{}", tr("지구력", "Stamina"), c.cost))
                    }
                    if !costs.is_empty() {
                        if !on {
                            details.push(costs.join("  "))
                        } else if c.time > 0 {
                            details.push(format!(
                                "{}  {}",
                                tr("유지 비용", "Upkeep"),
                                costs.join("  ")
                            ));
                        }
                    }
                    if let Some(moves) = w.mutation_use_cost(id) {
                        let mut duration =
                            format!("{} {}s", tr("소요", "Use"), seconds(moves.into()));
                        if let Some(left) = w.mutation_upkeep_in(id) {
                            let left_s = left / u64::from(crt_core::MOVES_PER_TURN);
                            let left_text = if left_s >= 60 {
                                super::format_duration(self.language, left_s)
                            } else {
                                format!("{}s", seconds(left))
                            };
                            duration.push_str(&format!(
                                "  {} {left_text}",
                                tr("다음 비용", "Upkeep in"),
                            ));
                        } else if c.time > 0 {
                            let every = if c.time >= 60 {
                                super::format_duration(self.language, u64::from(c.time))
                            } else {
                                format!("{}s", c.time)
                            };
                            duration.push_str(&format!(
                                "  {} {every}",
                                tr("유지 주기", "Upkeep every"),
                            ));
                        }
                        details.push(duration);
                    } else {
                        details.push(
                            tr("현재 사용할 수 없습니다.", "Unavailable in current state.").into(),
                        );
                    }
                }
                self.body_power_rows(game, menu, &mut entries, &mut details);
                tr(". 켜기 / 끄기 / 사용", ". toggle or use")
            }
            Purify => {
                let targets = w.purification_targets();
                entries.extend(
                    targets
                        .iter()
                        .map(|id| self.language.mutation_name(data, id).to_owned()),
                );
                if !w.accepts_mutagen() {
                    details.push(tr("몸이 변이 약물을 거부합니다.", "Mutagens rejected.").into());
                } else if let Some(shot) = w.smart_purifier() {
                    let med = w.instance(shot).expect("held medicine");
                    details.push(format!("#{shot}  {}", own(&med)));
                    if let Some(cost) = targets
                        .get(menu.index)
                        .and_then(|name| w.purification_preview(shot, name))
                    {
                        details.push(format!(
                            "{} {}s  ·  {}",
                            tr("소요", "Duration"),
                            seconds(cost.moves.into()),
                            if cost.syringe_on_ground {
                                tr("빈 주사기는 바닥에", "Syringe on floor")
                            } else {
                                tr("빈 주사기 반환", "Returns a syringe")
                            }
                        ));
                        details.push(format!(
                            "{} +{}  {} {:+}  {} {:+}",
                            tr("고통", "Pain"),
                            cost.pain,
                            tr("건강도", "Health"),
                            cost.health,
                            tr("자극", "Stim"),
                            cost.stimulant
                        ));
                    } else if !entries.is_empty() {
                        details.push(
                            tr("현재 사용할 수 없습니다.", "Unavailable in current state.").into(),
                        );
                    }
                } else {
                    details.push(tr("스마트 정화제 필요", "Smart shot required").into());
                }
                details.push(
                    tr(
                        "선천 특성과 임계점으로 보호된 변이는 제외됩니다.",
                        "Innate and threshold-locked traits are protected.",
                    )
                    .into(),
                );
                tr(
                    ". 선택한 변이 하나 정화   Esc 취소",
                    ". purify one selected trait   Esc cancel",
                )
            }
            Doses => {
                let mut injecting = false;
                for it in menu.items(w) {
                    if let Some(stack) = w.injection(it.id) {
                        let def = w.item_definition(stack.kind).expect("serum");
                        if entries.len() == menu.index {
                            injecting = true;
                            details.push(
                                if w.has_syringe() {
                                    tr("주사기 준비됨", "Syringe ready")
                                } else {
                                    tr("주사기 필요", "Syringe required")
                                }
                                .into(),
                            );
                            match def.injection.as_ref().expect("serum action") {
                                Injection::Mutagen { category, .. } => {
                                    let score = w
                                        .mutation_scores()
                                        .get(category.as_str())
                                        .copied()
                                        .unwrap_or_default();
                                    if let Some(cat) = w.map().catalog().mutation_category(category)
                                    {
                                        let low = cat.iv_min_mutations;
                                        let high = low + cat.iv_additional_mutations;
                                        let cat_name =
                                            self.language.mutation_category_name(data, category);
                                        details.push(format!(
                                            "{cat_name} {score}   {} {low}–{high}",
                                            tr("변이 시도", "Mutation rolls")
                                        ));
                                        details.push(format!(
                                            "{} -{} kcal  {} +{}  {} +{}",
                                            tr("시도당", "Per roll"),
                                            cat.iv_hunger.saturating_mul(10),
                                            tr("갈증", "Thirst"),
                                            cat.iv_thirst,
                                            tr("피로", "Fatigue"),
                                            cat.iv_fatigue
                                        ));
                                    }
                                }
                                Injection::Purifier => details.push(
                                    tr(
                                        "선천 특성과 임계점은 남습니다.",
                                        "Keeps innate traits and thresholds.",
                                    )
                                    .into(),
                                ),
                            }
                        }
                        entries.push(format!(
                            "#{}  {} ×{}   {}",
                            it.id,
                            tr("주사제", "Serum"),
                            stack.charges,
                            self.language.item_name(def)
                        ));
                        continue;
                    }
                    let food = w.food(it.id).expect("dose");
                    let definition = w.item_definition(food.kind).expect("ingestible");
                    let label = match definition.mutagen.as_ref().expect("mutagen") {
                        Mutagen::Purifier => tr("정화제", "Purifier"),
                        Mutagen::Oral(_) => tr("뮤타젠", "Mutagen"),
                    };
                    entries.push(format!(
                        "#{}  {label} ×{}   {}",
                        it.id,
                        food.portions,
                        self.language.item_name(definition)
                    ));
                }
                if !w.accepts_mutagen() {
                    tr("몸이 변이 약물을 거부합니다.", "Mutagens rejected.")
                } else if injecting {
                    tr(
                        ". 한 번 주사 · 빈 용기는 남습니다.",
                        ". inject one dose and keep the container",
                    )
                } else {
                    tr(
                        ". 한 번 섭취 · 빈 용기는 남습니다.",
                        ". take one dose and keep the container",
                    )
                }
            }
            Implants => {
                if menu.choosing_start {
                    details.push(
                        tr(
                            "자동 시동 기준  o 0%  t 25%  f 50%  s 75%  a 99%",
                            "Auto start  o 0%  t 25%  f 50%  s 75%  a 99%",
                        )
                        .into(),
                    );
                }
                for (i, (b, n)) in w.installed_bionics().enumerate() {
                    let state = if w.bionic_use(&b.id).is_some() {
                        tr("발동", "Use")
                    } else if w.bionic_runs(b) {
                        tr("1회", "Once")
                    } else if !w.bionic_switchable(b) {
                        tr("상시", "Passive")
                    } else if w.bionic_active(&b.id) {
                        tr("켬", "On")
                    } else {
                        tr("끔", "Off")
                    };
                    entries.push(format!(
                        "{state}  ×{n}  {}",
                        self.language.bionic_name(data, &b.id)
                    ));
                    if i == menu.index {
                        if !menu.choosing_start {
                            let shown = if w.bionic_sprite_visible(&b.id) {
                                tr("표시", "shown")
                            } else {
                                tr("숨김", "hidden")
                            };
                            let mut line = format!("H {} {shown}", tr("외형", "sprite"));
                            if let Some(saving) = w.bionic_fuel_saving(&b.id) {
                                let auto = w
                                    .bionic_auto_start(&b.id)
                                    .map_or_else(|| tr("끔", "off").into(), |n| format!("{n}%"));
                                let mode = if saving {
                                    tr("켬", "on")
                                } else {
                                    tr("끔", "off")
                                };
                                line.push_str(&format!(
                                    "  S {} {mode}  A {} {auto}",
                                    tr("절약", "save fuel"),
                                    tr("시동", "start")
                                ));
                            }
                            details.push(line);
                        }
                        if b.id == "bio_remote" {
                            let target = if w.bionic_active(&b.id) {
                                w.remote_vehicle()
                            } else {
                                w.bionic_remote_target()
                            };
                            details.push(
                                tr("연결 1 kJ · 24초마다 1 kJ", "Link 1 kJ · 1 kJ every 24 s")
                                    .into(),
                            );
                            details.push(target.and_then(|id| w.vehicle(id)).map_or_else(
                                || tr("연결 가능한 차량 없음", "No vehicle in range").to_owned(),
                                |v| self.language.vehicle_name(w, v).into_owned(),
                            ));
                        } else {
                            details.push(format!(
                                "{} {} J  {} {} J",
                                tr("활성화", "Activation"),
                                b.activation_j,
                                tr("유지", "Upkeep"),
                                b.upkeep_j
                            ));
                        }
                        if b.id == "bio_alarm" {
                            details.push(format!(
                                "{} {} J",
                                tr("5칸 안에서 감지할 때마다", "Per detection within 5 tiles"),
                                b.trigger_j
                            ));
                        }
                        if menu.bionic_aim(w).is_some() {
                            details.push(match menu.bionic_target(w) {
                                Some(p) => format!("{} {},{}", tr("목표", "Target"), p.x, p.y),
                                None => tr("목표: h/l/u/n", "Target: h/l/u/n").into(),
                            });
                        }
                        if menu.gun_aims(w) {
                            details.push(tr("+ 조준 · . 발사", "+ aim · . fire").into());
                        }
                        if let Some(space) = w.tank_space(b) {
                            details.push(format!(
                                "{} {}/{}  {} {}",
                                tr("체내 연료", "Tank"),
                                b.fuel_capacity - space,
                                b.fuel_capacity,
                                tr("발열", "Heat"),
                                w.implant_heat()
                            ));
                        }
                        let slots = b
                            .occupied_bodyparts
                            .iter()
                            .map(|(part, _)| {
                                format!(
                                    "{} {}/{}",
                                    super::effects::part(self.language, part),
                                    w.bionic_slots_used(part),
                                    w.map().catalog().bionic_slots(part)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("  ");
                        if w.bionic_slots_limited() && !slots.is_empty() {
                            details.push(slots);
                        }
                        if let Some(desc) = self.language.bionic_desc(data, &b.id) {
                            details.push(desc);
                        }
                    }
                }
                if let Some((b, _)) = w
                    .installed_bionics()
                    .nth(menu.index)
                    .filter(|(b, _)| w.is_gun_implant(b))
                {
                    if w.bionic_active(&b.id) {
                        tr(
                            ". 접기   : 장전   - 탄 빼기   * 조준",
                            ". retract   : reload   - unload   * aim",
                        )
                    } else if w.weapon_instance().is_some() {
                        tr(
                            "Esc 후 = 무기 넣기 또는 ; 소지품에서 놓기",
                            "Esc then = stow weapon or ; drop from inventory",
                        )
                    } else if w.implant_weapon().is_some() || w.mech_weapon().is_some() {
                        tr(
                            "사용 중인 내장 무기를 먼저 해제하세요.",
                            "Put away the other built-in weapon first.",
                        )
                    } else {
                        tr(". 펼치기   : 장전   * 조준", ". extend   : reload   * aim")
                    }
                } else {
                    tr(
                        ". 활성화 전환 · 상시 효과는 자동 적용",
                        ". toggle an active device · passive CBMs stay on",
                    )
                }
            }
            Install | Remove if w.surgery_enabled() => {
                let removal = menu.page == Remove;
                let selected =
                    if removal {
                        entries.extend(w.installed_bionics().map(|(b, n)| {
                            format!("×{n}  {}", self.language.bionic_name(data, &b.id))
                        }));
                        w.installed_bionics()
                            .nth(menu.index)
                            .map(|(b, _)| b.id.as_str())
                    } else {
                        let items = menu.items(w);
                        entries.extend(items.iter().map(|it| format!("#{}  {}", it.id, own(it))));
                        items.get(menu.index).map(|it| w.item_id(it.kind))
                    };
                if let Some(p) = selected.and_then(|id| w.surgery_preview(id, removal).ok()) {
                    let dur_s = u64::from(p.moves) / u64::from(crt_core::MOVES_PER_TURN);
                    let dur = if dur_s >= 60 {
                        super::format_duration(self.language, dur_s)
                    } else {
                        format!("{}s", seconds(p.moves.into()))
                    };
                    details.push(format!(
                        "{} {}  {} {}%  {dur}",
                        tr("난이도", "Difficulty"),
                        p.difficulty,
                        tr("무사고", "Success"),
                        p.chance,
                    ));
                    details.push(format!(
                        "{} {} / {}  {}",
                        tr("마취제 필요", "Anesthetic needed"),
                        p.anesthesia,
                        p.available,
                        if p.manual {
                            tr("수동 수술", "Manual")
                        } else if p.station {
                            tr("수술대 준비됨", "Autodoc ready")
                        } else {
                            tr("수술대 필요", "No Autodoc")
                        }
                    ));
                    if !p.cancels.is_empty() {
                        let cancels = p
                            .cancels
                            .iter()
                            .map(|id| self.language.mutation_name(data, id))
                            .collect::<Vec<_>>()
                            .join(", ");
                        details.push(format!(
                            "{}: {cancels}",
                            tr("제거되는 변이", "Removes traits")
                        ));
                    }
                    if let Some(id) = p.assistant {
                        details.push(format!("{} #{id}", tr("수술 보조자", "Surgical assistant")));
                    }
                    details.push(
                        if !p.compatible && !w.bionic_slots_limited() {
                            tr(
                                "장치와 선행 모듈을 확인하세요.",
                                "Check the device and its prerequisites.",
                            )
                        } else if !p.compatible {
                            tr(
                                "슬롯과 선행 모듈을 확인하세요.",
                                "Check slots and dependent implants.",
                            )
                        } else if removal {
                            tr(
                                "실패하면 장착 유지 · 회수품은 비멸균",
                                "Failure keeps implant · recovered CBM is unsterile",
                            )
                        } else {
                            tr(
                                "실패해도 설치되며 부상이나 고장 발생",
                                "Failure still installs with injury or a fault",
                            )
                        }
                        .into(),
                    );
                }
                if removal {
                    tr(". 모듈 제거", ". remove implant")
                } else {
                    tr(". 모듈 설치", ". install CBM")
                }
            }
            Remove => unreachable!("removal needs surgery"),
            Sterilize => {
                let items = menu.items(w);
                entries.extend(items.iter().map(|it| format!("#{}  {}", it.id, own(it))));
                if let Some((method, moves)) = items
                    .get(menu.index)
                    .and_then(|it| w.sterilization_preview(it.id))
                {
                    let label = if method == "chemical" {
                        tr("약품 멸균", "Chemical")
                    } else {
                        tr("고압 멸균", "Autoclave")
                    };
                    details.push(format!("{label}  {}s", seconds(moves.into())));
                } else {
                    details.push(
                        tr(
                            "응급 3 · 전자 1 · 멸균기 · 물 8 · 멸균팩",
                            "First aid 3, electronics 1, autoclave, water ×8, pouch",
                        )
                        .into(),
                    );
                    details.push(
                        tr(
                            "또는 응급 6 · 소독약 · 포장재",
                            "Or first aid 6, chemicals and bag",
                        )
                        .into(),
                    );
                }
                tr(". 회수한 모듈 멸균", ". sterilize recovered CBM")
            }
            Grid => {
                let n = w.implant_grid_limit();
                if n > 0 {
                    entries.push(format!("{}  {n} kJ", tr("전력망", "Local grid")));
                }
                details.push(
                    tr(
                        "케이블 모듈과 충전된 전력망 충전기 필요",
                        "Requires a cable implant and powered grid charger.",
                    )
                    .into(),
                );
                tr(". 전력망에서 충전", ". draw from grid")
            }
            Install => {
                for it in menu.items(w) {
                    entries.push(format!("#{}  {}", it.id, own(&it)));
                }
                details.push(format!(
                    "{} {}s",
                    tr("설치 시간", "Install time"),
                    seconds(w.elapsed_cost(600 * crt_core::MOVES_PER_TURN).into())
                ));
                tr(
                    ". 설치 완료 시 실물 모듈 소모",
                    ". install · only completed work consumes a CBM",
                )
            }
            Fuel => {
                let mut unit = 1000;
                for (i, it) in menu.items(w).into_iter().enumerate() {
                    if let Some(energy) = w.liquid_fuel_j(it.id) {
                        let stack = w.contents(it.id).expect("fuel");
                        if i == menu.index {
                            unit = energy;
                        }
                        entries.push(format!(
                            "#{}  ×{}  {}",
                            it.id,
                            stack.charges,
                            self.language.item_name_of(w, stack.kind)
                        ));
                        continue;
                    }
                    if let Some((ratio, energy)) = w.reactor_fuel(it.id) {
                        if i == menu.index {
                            unit = ratio.saturating_mul(energy);
                        }
                        entries.push(format!(
                            "#{}  ×{}  {}  (+{})",
                            it.id,
                            w.pack_charges(it.id).unwrap_or(1),
                            own(&it),
                            ratio
                        ));
                        continue;
                    }
                    let cell = w.battery(it.id).expect("charged cell");
                    entries.push(format!(
                        "#{}  {}/{} kJ  {}",
                        it.id,
                        cell.charges,
                        cell.capacity,
                        own(&it)
                    ));
                }
                let n = menu
                    .amount
                    .map_or_else(|| tr("최대", "Max").to_owned(), |n| n.to_string());
                details.push(format!(
                    "{} {n}  ·  {unit} J / {}",
                    tr("* 수량", "* amount"),
                    tr("충전 단위", "charge")
                ));
                if unit == 1000 && !w.has_bionic("bio_batteries") {
                    let bat_sys = self.language.bionic_name(data, "bio_batteries");
                    details.push(if self.language.korean() {
                        format!("{bat_sys}이(가) 필요합니다.")
                    } else {
                        format!("Install {bat_sys} first.")
                    });
                }
                if w.implant_fuel().is_some() {
                    tr(
                        "* 수량  . 체내 저장 · B에서 발전기 켜기",
                        "* amount  . fill tank  B switch generator",
                    )
                } else {
                    tr("* 수량 입력   . 충전", "* set amount   . transfer energy")
                }
            }
            Books => {
                let lessons = PowersMenu::lessons(w);
                let duration = menu.practice_duration(w);
                let has_resume = matches!(lessons.last(), Some(BookLesson::Resume(_)));
                let resumes = matches!(lessons.get(menu.index), Some(BookLesson::Resume(_)));
                if !lessons.is_empty() && w.cannot_read_small() {
                    let warning = tr(
                        "돋보기가 없으면 읽을 수 없습니다.",
                        "You need reading glasses to read.",
                    );
                    details.push(warning.into());
                }
                if !lessons.is_empty() && !w.can_read_spellbook() {
                    let warning = if resumes {
                        tr(
                            "어두워서 한 턴 후 학습이 취소됩니다.",
                            "Too dark. Study stops after one turn.",
                        )
                    } else {
                        tr(
                            "어둡습니다. 밝은 칸에서 읽으세요.",
                            "Too dark. Move into the light to read.",
                        )
                    };
                    details.push(warning.into());
                }
                for (idx, lesson) in lessons.into_iter().enumerate() {
                    let (id, name) = match lesson {
                        BookLesson::Manual { book, spell } => (book, spell),
                        BookLesson::Resume(study) => {
                            let action = if study.practice.is_some() {
                                tr("연습 계속", "Resume practice")
                            } else {
                                tr("이어 읽기", "Resume")
                            };
                            entries.push(format!(
                                "{action}  {}",
                                self.language.spell_name(data, study.spell)
                            ));
                            if idx == menu.index {
                                if let Some(practice) = study.practice {
                                    let progress =
                                        w.spell_progress(study.spell).expect("known spell");
                                    let next = progress
                                        .next
                                        .map_or_else(|| "MAX".to_owned(), |n| n.to_string());
                                    let skill = if skill_practice_off(w, study.spell) {
                                        tr("기술 연습 꺼짐", "Skill practice off").to_owned()
                                    } else {
                                        format!("{} {}", tr("기술", "Skill"), progress.skill)
                                    };
                                    details.push(format!(
                                        "XP {}/{}  {skill}  {} +{} XP",
                                        progress.xp,
                                        next,
                                        tr("이전", "Prior"),
                                        practice.earned
                                    ));
                                }
                                if study.practice.is_some_and(|p| p.until_level) {
                                    details.push(
                                        tr(
                                            "다음 주문 레벨까지 연습",
                                            "Practice until the next spell level",
                                        )
                                        .into(),
                                    );
                                } else {
                                    details.push(format!(
                                        "{} {}/{}   {} {}s",
                                        tr("남은 작업", "Work left"),
                                        study.remaining,
                                        study.required,
                                        tr("예상", "Est."),
                                        seconds(study.moves.into())
                                    ));
                                }
                                details.push(
                                    tr(
                                        "다른 행동으로 시간이 흐르면 취소됩니다.",
                                        "Any other action that takes time cancels this.",
                                    )
                                    .into(),
                                );
                            }
                            continue;
                        }
                    };
                    let it = w.instance(id).expect("carried book");
                    let progress = w.spell_progress(name);
                    let action = if !w.spell_progression() {
                        ""
                    } else if progress.is_some() {
                        tr("연습 ", "Practice ")
                    } else {
                        tr("학습 ", "Learn ")
                    };
                    let spell_label = self.language.spell_name(data, name);
                    entries.push(format!("{action}#{id}  {spell_label}  ({})", own(&it)));
                    if idx == menu.index && w.spell_progression() {
                        if let Some(duration) = duration {
                            let choice = self.language.practice_time(duration);
                            let text = if let Some(moves) = w.book_practice_moves(duration) {
                                let est_s = u64::from(moves) / u64::from(crt_core::MOVES_PER_TURN);
                                let est = if est_s >= 60 {
                                    super::format_duration(self.language, est_s)
                                } else {
                                    format!("{}s", seconds(moves.into()))
                                };
                                format!(
                                    "{} {choice}   {} {est}",
                                    tr("연습 시간", "Practice time"),
                                    tr("예상", "Est."),
                                )
                            } else {
                                choice.to_owned()
                            };
                            details.push(text);
                        } else {
                            let moves = w.spell_study_time(name).expect("known lesson");
                            let dur_s = u64::from(moves) / u64::from(crt_core::MOVES_PER_TURN);
                            let dur = if dur_s >= 60 {
                                super::format_duration(self.language, dur_s)
                            } else {
                                format!("{}s", seconds(moves.into()))
                            };
                            details.push(format!("{} {dur}", tr("소요 시간", "Duration")));
                        }
                        if let Some(p) = progress {
                            let mut line = format!(
                                "XP {}/{}   {} {:.1}%",
                                p.xp,
                                p.next.unwrap_or(p.xp),
                                tr("실패", "Fail"),
                                f64::from(p.failure_bps) / 100.
                            );
                            if duration.is_some() && skill_practice_off(w, name) {
                                line.push_str(tr("   기술 연습 꺼짐", "   Skill practice off"));
                            }
                            details.push(line);
                        }
                    }
                }
                if resumes {
                    tr(
                        "E 이어 읽기 선택   . 계속",
                        "E select active study   . continue",
                    )
                } else if duration.is_some() {
                    if has_resume {
                        tr(
                            ", ; 연습 시간   . 연습   E 이어 읽기 선택",
                            ", ; duration   . practice   E select active study",
                        )
                    } else {
                        tr(", ; 연습 시간   . 연습", ", ; duration   . practice")
                    }
                } else if has_resume {
                    tr(
                        "E 이어 읽기 선택   . 학습 또는 연습",
                        "E select active study   . learn or practice",
                    )
                } else if w.spell_progression() {
                    tr(
                        ". 선택한 주문 학습 또는 연습",
                        ". learn or practice the selected spell",
                    )
                } else {
                    details.push(
                        tr(
                            "소지한 교재에서 모르는 주문만 표시합니다.",
                            "Only new spells from carried books are listed.",
                        )
                        .into(),
                    );
                    tr(
                        ". 주문 학습 10분 · 중단 시 재시도",
                        ". study for 10 minutes · retry if interrupted",
                    )
                }
            }
            Spells => {
                let targets = PowersMenu::targets(w);
                if let Some(p) = menu.aim.or_else(|| targets.get(menu.target).copied()) {
                    let name = if p == w.player() {
                        tr("자신", "Self")
                    } else if !w.can_see(p) {
                        tr("미확인", "Unseen")
                    } else if let Some(n) = w.npc_at(p).filter(|_| w.arcana_enabled()) {
                        self.language.resident_name(w, &n.name)
                    } else {
                        w.monsters()
                            .iter()
                            .find(|m| m.position == p && w.can_see_monster(m))
                            .map_or(tr("지면", "Ground"), |m| self.live_monster(game, m).2)
                    };
                    for (idx, (spell, level)) in PowersMenu::spells(w).enumerate() {
                        let spell_label = self.language.spell_name(data, &spell.id);
                        let mut row = format!("Lv {level}  {spell_label}");
                        if let Some(progress) = w.spell_progress(&spell.id) {
                            row.push_str(&format!(
                                "  {} {:.1}%",
                                tr("실패", "Fail"),
                                f64::from(progress.failure_bps) / 100.
                            ));
                        }
                        entries.push(row);
                        if idx != menu.index {
                            continue;
                        }
                        class_bonus = w.is_class_bonus_spell(&spell.id);
                        let draws = spell.effect == Some(crt_core::SpellEffect::Wonder);
                        if let Some(rules) = &spell.rules {
                            let reach = w.spell_reach(&spell.id, p).unwrap_or_default();
                            // Name whoever else the spell would hurt or help.
                            let mut others = String::new();
                            if !reach.friends.is_empty() {
                                others.push_str(&format!(
                                    "  {} {}",
                                    tr("아군", "allies"),
                                    reach.friends.len()
                                ));
                            }
                            if reach.caster && p != w.player() {
                                others.push_str(tr("  자신", "  you"));
                            }
                            let shape = match rules.shape {
                                SpellShape::Line => tr("직선", "Line"),
                                SpellShape::Cone => tr("부채꼴", "Cone"),
                                SpellShape::Projectile => tr("투사체", "Shot"),
                                SpellShape::Blast => tr("지정", "Target"),
                            };
                            let shape = match spell.effect {
                                Some(crt_core::SpellEffect::Push) if spell.power(level).0 < 0 => {
                                    tr("당기기", "Pull")
                                }
                                Some(crt_core::SpellEffect::Push) => tr("밀치기", "Push"),
                                Some(crt_core::SpellEffect::Dash) => tr("돌진", "Dash"),
                                _ if spell.flags.contains("SWAP_POS")
                                    && w.map().catalog().extended_spells() =>
                                {
                                    tr("위치 교환", "Swap")
                                }
                                _ if draws || spell.flags.contains("RANDOM_TARGET") => {
                                    tr("무작위", "Random")
                                }
                                _ => shape,
                            };
                            // A long name gives way to the warning behind it.
                            let rest = format!(
                                " ({},{})  {} {}{others}",
                                p.x,
                                p.y,
                                tr("가시 적", "seen foes"),
                                reach.foes.len()
                            );
                            let room = width.saturating_sub(shape.width() + 2 + rest.width());
                            details.push(format!("{shape}  {}{rest}", fit_name(name, room)));
                        } else {
                            details.push(format!(
                                "{} {}/{}   {name} ({},{})",
                                tr("대상", "Target"),
                                menu.target + 1,
                                targets.len(),
                                p.x,
                                p.y
                            ));
                        }
                        if let Ok(cast) = w.preview_spell(&spell.id, p) {
                            let aim = spell.accuracy(cast.level).map_or_else(String::new, |n| {
                                format!("  {} {n}%", tr("명중", "Hit"))
                            });
                            details.push(format!(
                                "{} {}  {} {}..{}  {}s{aim}",
                                self.language.energy(cast.energy),
                                cast.cost,
                                if draws {
                                    tr("추첨", "Draws")
                                } else {
                                    tr("위력", "Power")
                                },
                                cast.power.0,
                                cast.power.1,
                                seconds(cast.moves.into())
                            ));
                            if let Some(r) =
                                spell.rules.as_ref().filter(|r| r.followups().len() > 0)
                            {
                                let (id, own) = r.followups().next().expect("has child");
                                let follow_name = self.language.spell_name(data, id);
                                let target = if own {
                                    tr(" · 자신", " · self")
                                } else {
                                    ""
                                };
                                details.push(format!(
                                    "{} {} · {follow_name}{target}",
                                    if draws {
                                        tr("무작위 후보", "Random from")
                                    } else {
                                        tr("추가 효과", "Follow-ups")
                                    },
                                    r.followups().len()
                                ));
                            } else if let Some(part) = cast.blood_part {
                                details.push(format!(
                                    "{} {}",
                                    tr("채혈 부위", "Blood from"),
                                    self.language.body_part(part)
                                ));
                            } else if let Some(r) =
                                spell.rules.as_ref().filter(|r| r.product.is_some())
                            {
                                let product = r.product.as_deref().expect("named product");
                                let product_name = if spell.effect
                                    == Some(crt_core::SpellEffect::Summon)
                                {
                                    self.language.monster_name_by_id(data, product)
                                } else if spell.effect == Some(crt_core::SpellEffect::Transform) {
                                    data.terrain(product)
                                        .or_else(|| data.furniture(product))
                                        .map_or(product, |d| {
                                            self.language.terrain_or_furniture_name(d)
                                        })
                                } else {
                                    self.language.item_name_by_id(data, product)
                                };
                                let duration = r.duration(level);
                                let time = if spell.effect == Some(crt_core::SpellEffect::Transform)
                                {
                                    tr("지형 변환", "terrain change").to_owned()
                                } else if spell.flags.contains("PERMANENT") {
                                    tr("영구", "permanent").to_owned()
                                } else if duration >= 60 {
                                    super::format_duration(self.language, u64::from(duration))
                                } else {
                                    format!("{duration}s")
                                };
                                details.push(format!("{product_name} · {time}"));
                            } else if let Some(kind) =
                                spell.rules.as_ref().and_then(|r| r.field_kind())
                            {
                                details.push(format!(
                                    "{} {}",
                                    tr("필드", "Field"),
                                    self.language.field_name(kind)
                                ));
                            } else if let Some(r) =
                                spell.rules.as_ref().filter(|r| r.status.is_some())
                            {
                                let (short, long) = spell.seconds(level).into_inner();
                                let id = r.status.as_deref().unwrap_or_default();
                                let mut line = self.language.spell_status(id).to_owned();
                                if short == long {
                                    line.push_str(&format!(" {short}s"));
                                } else {
                                    line.push_str(&format!(" {short}..{long}s"));
                                }
                                if let Some(left) = w.spell_time_left(spell, p) {
                                    line.push_str(&format!("  {} {left}s", tr("남음", "Left")));
                                }
                                details.push(line);
                            } else {
                                details.push(format!(
                                    "{} {}  {} {}  {} ({},{})",
                                    tr("사거리", "Range"),
                                    cast.range,
                                    match spell.rules.as_ref().map(|r| r.shape) {
                                        Some(SpellShape::Cone) => tr("각도", "Angle"),
                                        Some(SpellShape::Line) => tr("폭", "Width"),
                                        _ => tr("반경", "Radius"),
                                    },
                                    cast.radius,
                                    tr("도착", "Impact"),
                                    cast.impact.x,
                                    cast.impact.y
                                ));
                            }
                            if let Some(desc) = self.language.spell_desc(data, &spell.id) {
                                details.push(desc);
                            }
                        } else if let Some(req) =
                            spell.rules.as_ref().and_then(|r| r.components.as_ref())
                        {
                            for group in req.components.iter().take(2) {
                                let items = group
                                    .iter()
                                    .map(|c| {
                                        format!(
                                            "{}×{}",
                                            self.language.item_name_by_id(data, &c.id),
                                            c.count
                                        )
                                    })
                                    .collect::<Vec<_>>()
                                    .join("/");
                                details.push(format!("{} {items}", tr("재료", "Needs")));
                            }
                        } else {
                            details.push(
                                tr(
                                    "대상, 사거리 또는 에너지를 확인하세요.",
                                    "Check target, range and energy.",
                                )
                                .into(),
                            );
                        }
                    }
                }
                if w.spell_progression()
                    && PowersMenu::spells(w)
                        .nth(menu.index)
                        .is_some_and(|(s, l)| s.targets.contains("ground") && s.range(l) > 0)
                {
                    tr(
                        ", ; 대상  H/L/U/N 좌우상하  . 시전",
                        ", ; target  H/L/U/N left/right/up/down  . cast",
                    )
                } else {
                    tr(", ; 대상 변경   . 시전", ", ; change target   . cast")
                }
            }
        };
        let count = entries.len();
        let page = usize::from(rows.saturating_sub(15)).max(1);
        lines.push(self.paint(
            DIM,
            line(&format!(
                "{} {}/{}{}",
                tr("선택", "Selection"),
                if count == 0 { 0 } else { menu.index + 1 },
                count,
                if class_bonus {
                    tr("   클래스 보너스", "   Class bonus")
                } else {
                    ""
                }
            )),
        ));
        if entries.is_empty() {
            lines.push(line(tr("선택할 대상이 없습니다.", "No eligible entries.")));
        }
        for (i, label) in entries
            .iter()
            .enumerate()
            .skip(menu.index / page * page)
            .take(page)
        {
            let (marker, color) = if menu.index == i {
                ('>', AMBER)
            } else {
                (' ', WATER)
            };
            lines.push(self.paint(color, line(&format!("{marker} {}   {label}", i + 1))));
        }
        let reserved = 6 + usize::from(menu.blocked);
        let detail_budget = usize::from(rows).saturating_sub(lines.len() + reserved);
        let mut detail_used = 0usize;
        for detail in details {
            for wrapped in super::panels::wrap(&detail, width) {
                if detail_used >= detail_budget {
                    break;
                }
                lines.push(format!("  {wrapped}"));
                detail_used += 1;
            }
            if detail_used >= detail_budget {
                break;
            }
        }
        if menu.blocked {
            let reason = blocked_text(menu.blocked_reason, self.language);
            lines.push(self.paint(DANGER, line(reason)));
        }
        #[cfg(feature = "lua")]
        let lua_help = (menu.device.is_some() || menu.hair.is_some()).then(|| {
            let cancel = if menu.short_lua_list(count) {
                tr("0 취소", "0 cancel")
            } else {
                tr("Esc 취소", "Esc cancel")
            };
            format!("{help} · {cancel}")
        });
        #[cfg(feature = "lua")]
        let help = lua_help.as_deref().unwrap_or(help);
        lines.push(self.paint(MINT, line(help)));
        lines.push(line(tr(
            "[ ] 탭 이동   J/K 또는 번호 선택   Esc 닫기",
            "[ ] tabs   J/K or number select   Esc close",
        )));
        lines.push(line(tr(
            "P 저장   R 재시작   Q 종료",
            "P save   R restart   Q quit",
        )));
        lines
    }
}
