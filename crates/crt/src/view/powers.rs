//! Inspect mutations, physical implants and lessons. All cast numbers come
//! from the same target-specific preview used by the simulation.

use super::{fit_name, seconds, Language, View, AMBER, DANGER, DIM, MINT, WATER};
use crate::{
    controls::{PowersMenu, PowersPage, Session},
    mission::Mission,
};
use crt_core::{Mutagen, SpellEnergy};

impl Language {
    fn power_page(self, page: PowersPage) -> &'static str {
        use PowersPage::*;
        match page {
            Mutations => self.text("돌연변이", "Mutations"),
            Doses => self.text("유발제·정화제", "Doses"),
            Implants => self.text("생체공학", "Bionics"),
            Install => self.text("모듈 설치", "Install CBM"),
            Fuel => self.text("배터리 충전", "Battery fuel"),
            Spells => self.text("주문", "Spells"),
            Books => self.text("주문 교재", "Spellbooks"),
        }
    }

    fn energy(self, energy: SpellEnergy) -> &'static str {
        match energy {
            SpellEnergy::Mana => self.text("마나", "Mana"),
            SpellEnergy::Stamina => self.text("지구력", "Stamina"),
            SpellEnergy::Bionic => "kJ",
            SpellEnergy::None => self.text("무료", "Free"),
        }
    }
}

impl View {
    pub(super) fn powers_feedback(&self, game: &Mission, width: usize) -> Option<String> {
        use PowersPage::*;
        let tr = |ko, en| self.language.text(ko, en);
        let r = game.campaign.as_ref()?.powers_report?;
        let text = match r.action {
            _ if !r.complete => tr("작업 중단", "Interrupted").to_owned(),
            Doses => format!("{} {}", tr("섭취 후 변이 수", "Traits after dose"), r.units),
            Implants if r.units > 0 => tr("모듈 활성화", "Implant active").into(),
            Implants => tr("모듈 비활성화", "Implant off").into(),
            Install => tr("모듈 설치 완료", "CBM installed").into(),
            Fuel => format!("{} +{} kJ", tr("충전", "Charged"), r.units),
            Spells if r.healed != 0 => format!("{} +{} HP", tr("치유", "Healed"), r.healed),
            Spells => format!(
                "{} {}  {} {}",
                tr("명중", "Hits"),
                r.hits,
                tr("피해", "Damage"),
                r.units
            ),
            Books => tr("주문 습득", "Spell learned").into(),
            Mutations => return None,
        };
        Some(fit_name(&format!("{text}  {}s", seconds(r.moves)), width))
    }

    pub(super) fn powers_panel(&self, s: &Session, cols: u16, rows: u16) -> Vec<String> {
        use PowersPage::*;
        let game = &s.mission;
        let w = &game.world;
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
            line(if w.magic_enabled() {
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
                    let mut text = format!(
                        "{} {}/{} J",
                        tr("전력", "Power"),
                        w.bionic_power_j(),
                        w.bionic_capacity_j()
                    );
                    if w.magic_enabled() {
                        text.push_str(&format!(
                            "   {} {}/{}",
                            tr("마나", "Mana"),
                            w.mana(),
                            w.max_mana()
                        ));
                    }
                    text
                }),
            ),
        ];
        let mut entries = Vec::new();
        let mut details = Vec::new();
        let help = match menu.page {
            Mutations => {
                for m in w.mutations() {
                    let kind = if m.supported() {
                        tr("효과 적용", "Effective")
                    } else {
                        tr("특성", "Trait")
                    };
                    entries.push(format!("{}   {kind}", m.id));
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
                    "변이 효과는 자동 적용됩니다. D 섭취",
                    "Traits apply automatically. D for doses",
                )
            }
            Doses => {
                for it in menu.items(w) {
                    let food = w.food(it.id).expect("dose");
                    let definition = w.item_definition(food.kind).expect("ingestible");
                    let label = match definition.mutagen.as_ref().expect("mutagen") {
                        Mutagen::Purifier => tr("정화제", "Purifier"),
                        Mutagen::Oral(_) => tr("유발제", "Mutagen"),
                    };
                    entries.push(format!(
                        "#{}  {label} ×{}   {}",
                        it.id, food.portions, definition.id
                    ));
                }
                tr(
                    ". 한 번 섭취 · 빈 용기는 남습니다.",
                    ". take one dose and keep the container",
                )
            }
            Implants => {
                for (i, (b, n)) in w.installed_bionics().enumerate() {
                    let state = if !b.switchable() {
                        tr("상시", "Passive")
                    } else if w.bionic_active(&b.id) {
                        tr("켬", "On")
                    } else {
                        tr("끔", "Off")
                    };
                    entries.push(format!("{state}  ×{n}  {}", b.id));
                    if i == menu.index {
                        details.push(format!(
                            "{} {} J  {} {} J",
                            tr("활성화", "Activation"),
                            b.activation_j,
                            tr("유지", "Upkeep"),
                            b.upkeep_j
                        ));
                        let slots = b
                            .occupied_bodyparts
                            .iter()
                            .map(|(part, _)| {
                                format!(
                                    "{part} {}/{}",
                                    w.bionic_slots_used(part),
                                    w.map().catalog().bionic_slots(part)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("  ");
                        if !slots.is_empty() {
                            details.push(slots);
                        }
                    }
                }
                tr(
                    ". 활성화 전환 · 상시 효과는 자동 적용",
                    ". toggle an active device · passive CBMs stay on",
                )
            }
            Install => {
                for it in menu.items(w) {
                    entries.push(format!("#{}  {}", it.id, w.item_id(it.kind)));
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
                for it in menu.items(w) {
                    let cell = w.battery(it.id).expect("charged cell");
                    entries.push(format!(
                        "#{}  {}/{} kJ  {}",
                        it.id,
                        cell.charges,
                        cell.capacity,
                        w.item_id(it.kind)
                    ));
                }
                let n = menu
                    .amount
                    .map_or_else(|| tr("최대", "Max").to_owned(), |n| n.to_string());
                details.push(format!(
                    "{} {n}  ·  1 kJ / {}",
                    tr("* 수량", "* amount"),
                    tr("충전 단위", "charge")
                ));
                if !w.has_bionic("bio_batteries") {
                    details.push(
                        tr(
                            "배터리 시스템이 필요합니다.",
                            "Install bio_batteries first.",
                        )
                        .into(),
                    );
                }
                tr("* 수량 입력   . 충전", "* set amount   . transfer energy")
            }
            Books => {
                for (id, name) in PowersMenu::lessons(w) {
                    let it = w.instance(id).expect("carried book");
                    entries.push(format!("#{id}  {name}  ({})", w.item_id(it.kind)));
                }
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
            Spells => {
                let targets = PowersMenu::targets(w);
                if let Some(&p) = targets.get(menu.target) {
                    let name = if p == w.player() {
                        tr("자신", "Self")
                    } else {
                        w.monsters()
                            .iter()
                            .find(|m| m.position == p)
                            .map_or("?", |m| self.live_monster(game, m).2)
                    };
                    for (idx, (spell, level)) in w.known_spells().enumerate() {
                        entries.push(format!("Lv {level}  {}", spell.id));
                        if idx != menu.index {
                            continue;
                        }
                        details.push(format!(
                            "{} {}/{}   {name} ({},{})",
                            tr("대상", "Target"),
                            menu.target + 1,
                            targets.len(),
                            p.x,
                            p.y
                        ));
                        if let Ok(cast) = w.preview_spell(&spell.id, p) {
                            details.push(format!(
                                "{} {}  {} {}..{}  {}s",
                                self.language.energy(cast.energy),
                                cast.cost,
                                tr("위력", "Power"),
                                cast.power.0,
                                cast.power.1,
                                seconds(cast.moves.into())
                            ));
                            details.push(format!(
                                "{} {}  {} {}  {} ({},{})",
                                tr("사거리", "Range"),
                                cast.range,
                                tr("반경", "Radius"),
                                cast.radius,
                                tr("도착", "Impact"),
                                cast.impact.x,
                                cast.impact.y
                            ));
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
                tr(", ; 대상 변경   . 시전", ", ; change target   . cast")
            }
        };
        let count = entries.len();
        let page = usize::from(rows.saturating_sub(15)).max(1);
        lines.push(self.paint(
            DIM,
            line(&format!(
                "{} {}/{}",
                tr("선택", "Selection"),
                if count == 0 { 0 } else { menu.index + 1 },
                count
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
        for detail in details.into_iter().take(3) {
            lines.push(line(&detail));
        }
        if menu.blocked {
            lines.push(self.paint(
                DANGER,
                line(tr(
                    "사용할 수 없습니다. 시간은 흐르지 않았습니다.",
                    "Action unavailable. No time spent.",
                )),
            ));
        }
        lines.push(self.paint(MINT, line(help)));
        lines.push(line(tr(
            "[ ] 페이지   J/K 또는 번호 선택   Esc 닫기",
            "[ ] tabs   J/K or number select   Esc close",
        )));
        lines.push(line(tr(
            "P 저장   R 재시작   Q 종료",
            "P save   R restart   Q quit",
        )));
        lines
    }
}
