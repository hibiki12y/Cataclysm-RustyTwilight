//! Inspect visible attackers, reachable bodies and currently usable martial
//! techniques. Defensive reactions remain automatic, never paid selections.

use super::{effects, fit_name, seconds, Language, Place, View, AMBER, DANGER, DIM, MINT, WATER};
use crate::{
    controls::{Session, TacticsAction, TacticsMenu, TacticsPage},
    mission::Mission,
};
use crt_core::{AttackNotice, Combatant, SpecialAttack, ZombieKind};
use unicode_width::UnicodeWidthStr;

/// Reserve space for each condition before paging the choices. A category
/// list can wrap at a slash without splitting a BN id.
fn technique_details(details: &[String], width: usize) -> Vec<String> {
    let mut lines = Vec::<String>::new();
    for detail in details {
        let mut separator = "   ";
        for part in detail.split_inclusive('/') {
            if let Some(line) = lines
                .last_mut()
                .filter(|s| s.width() + separator.len() + part.width() <= width)
            {
                line.push_str(separator);
                line.push_str(part);
            } else {
                lines.push(part.to_owned());
            }
            separator = "";
        }
    }
    lines
}

/// One part of the HUD line per attack that the survivor noticed, newest
/// first, because the cut of a long line removes its end. Equal ones in a row
/// are counted.
fn attack_rows<'n>(
    language: Language,
    name: impl Fn(&str) -> String,
    notices: impl Iterator<Item = AttackNotice<'n>>,
) -> Vec<String> {
    let mut rows = Vec::<(String, usize)>::new();
    for notice in notices {
        let text = match notice.line {
            // `%s` stands for a monster, whose name only the client knows.
            Some(line) => language
                .text(&line.ko, &line.en)
                .replace("%s", &name(notice.subject)),
            None => {
                let attack = language.text(&notice.name.ko, &notice.name.en);
                format!("{}: {attack}", name(notice.attacker))
            }
        };
        match rows.last_mut() {
            Some((last, count)) if *last == text => *count += 1,
            _ => rows.push((text, 1)),
        }
    }
    rows.into_iter()
        .rev()
        .map(|(text, count)| {
            if count == 1 {
                text
            } else {
                format!("{text} x{count}")
            }
        })
        .collect()
}

impl Language {
    fn symptom(self, kind: crt_core::Symptom) -> &'static str {
        use crt_core::Symptom::*;
        match kind {
            HealthTarget => self.text("건강 목표치", "Health target"),
            Health => self.text("건강도", "Health"),
            Thirst => self.text("갈증", "Thirst"),
            Fatigue => self.text("피로", "Fatigue"),
            Pain => self.text("고통", "Pain"),
            Damage => self.text("신체 피해", "Injury"),
            Sleep => self.text("의식 상실", "Blackout"),
            Painkiller => self.text("진통", "Pain relief"),
            Cough => self.text("기침", "Cough"),
            Vomit => self.text("구토", "Vomiting"),
            Stamina => self.text("지구력", "Stamina"),
            Stimulant => self.text("각성", "Stimulant"),
            Radiation => self.text("방사능", "Radiation"),
        }
    }

    fn tactic(self, page: TacticsPage) -> &'static str {
        use TacticsPage::*;
        match page {
            Threats => self.text("위협", "Threats"),
            Corpses => self.text("시체", "Corpses"),
            Styles => self.text("무술", "Styles"),
            Techniques => self.text("기술", "Techniques"),
            Manuals => self.text("교재", "Manuals"),
            Weapons => self.text("무기 공격", "Weapon attacks"),
            Effects => self.text("상태 효과", "Effects"),
        }
    }
    pub(super) fn combat_condition(self, kind: crt_core::CombatCondition) -> &'static str {
        use crt_core::CombatCondition::*;
        match kind {
            Downed => self.text("넘어짐", "Down"),
            Dazed => self.text("멍함", "Dazed"),
            Poisoned => self.text("중독", "Poisoned"),
            BadlyPoisoned => self.text("심한 중독", "Badly poisoned"),
            Weakened => self.text("쇠약", "Weakened"),
            Unsteady => self.text("휘청임", "Unsteady"),
            Blinded => self.text("담즙에 눈멂", "Bile blindness"),
            Sapped => self.text("수액 뒤덮임", "Sap-coated"),
            Glowing => self.text("빛나는 점액", "Glowing goo"),
        }
    }
    fn monster_state(self, state: crt_core::ConditionView) -> String {
        use crt_core::MonsterCondition::Deaf;
        // Every level deafens a monster.
        let level = if state.kind == Deaf { 3 } else { state.level };
        let name = effects::name(self, state.kind.effect(), level);
        let times = if state.level > 1 && state.kind != Deaf {
            format!(" ×{}", state.level)
        } else {
            String::new()
        };
        format!("{name}{times} {}s", seconds(state.remaining_moves))
    }
    fn bond(self, binding: crt_core::Binding) -> String {
        use crt_core::Binding::*;
        let tied = self.text("묶임", "Tied up");
        match binding {
            Loose => tied.into(),
            Net => format!("{tied} ({})", self.text("그물", "net")),
            Bolas => format!("{tied} ({})", self.text("볼라", "bolas")),
        }
    }
    fn conditions(self, game: &Mission) -> Vec<String> {
        let mut conditions = game
            .world
            .combat_conditions()
            .into_iter()
            .map(|(kind, remaining)| {
                format!("{} {}s", self.combat_condition(kind), seconds(remaining))
            })
            .collect::<Vec<_>>();
        for (name, moves) in [
            (self.text("눈멂", "Blind"), game.world.blind_moves()),
            (
                self.text("투명", "Invisible"),
                game.world.native_invisible_moves(),
            ),
        ] {
            if moves > 0 {
                conditions.push(format!("{name} {}s", seconds(moves)));
            }
        }
        if game.world.martial_conditions_enabled() && game.world.working_arms() == 0 {
            conditions.push(
                self.text(
                    "양팔 사용 불가 · 피해 10%",
                    "Both arms disabled · 10% damage",
                )
                .into(),
            );
        }
        let effects: Vec<_> = game
            .world
            .native_modifiers()
            .filter(|e| !effects::is_hidden(e.id))
            .collect();
        let relic_effects = effects::extra_relic_effects(&game.world);
        let spell_effects = effects::extra_spell_effects(&game.world, game.world.map().catalog());
        // Blindness has its own entry above.
        let total = effects.len() + relic_effects.len() + spell_effects.len();
        if total > 0 {
            let mut line = format!("E {} {total}", self.text("상태 효과", "Effects"));
            if let Some(first) = effects.iter().find(|e| e.id != "blind") {
                line += &format!(
                    "   {} ×{} {}s",
                    effects::name(self, first.id, first.intensity),
                    first.intensity,
                    seconds(first.remaining_moves)
                );
            } else if let Some((id, intensity)) = relic_effects.first() {
                line += &format!(
                    "   {} ×{intensity}",
                    effects::relic_name(self, game.world.map().catalog(), id, *intensity)
                );
            } else if let Some((id, intensity, secs)) = spell_effects.first() {
                line += &format!(
                    "   {} ×{intensity} {secs}s",
                    effects::relic_name(self, game.world.map().catalog(), id, *intensity)
                );
            }
            conditions.push(line);
        }
        conditions
    }
    pub(super) fn special(self, attack: SpecialAttack) -> &'static str {
        match attack {
            SpecialAttack::Leap => self.text("도약", "Leap"),
            SpecialAttack::Lunge => self.text("돌진", "Lunge"),
            SpecialAttack::RangedPull => self.text("끌어당기기", "Pull"),
            SpecialAttack::GrabDrag => self.text("붙잡고 끌기", "Drag"),
            SpecialAttack::Tazer => self.text("전기 충격", "Taser"),
            SpecialAttack::Boomer => self.text("담즙 분사", "Bile"),
            SpecialAttack::ShriekStun => self.text("충격 비명", "Stunning shriek"),
            SpecialAttack::HulkSwing => self.text("휩쓸기", "Wide swing"),
            SpecialAttack::HulkLift => self.text("들어 메치기", "Lift and smash"),
            SpecialAttack::Impale => self.text("관통", "Impale"),
            SpecialAttack::LesserImpale => self.text("찌르기", "Pierce"),
            SpecialAttack::Slam => self.text("몸통박치기", "Slam"),
            SpecialAttack::Inject => self.text("독 주입", "Inject"),
            SpecialAttack::Sting => self.text("독침", "Sting"),
            SpecialAttack::Tentacle => self.text("촉수", "Tentacle"),
            SpecialAttack::LongSwipe => self.text("긴 할퀴기", "Long swipe"),
            SpecialAttack::Stretch => self.text("팔 뻗기", "Stretch"),
            SpecialAttack::CutThroat => self.text("목 베기", "Throat cut"),
            SpecialAttack::Stagger => self.text("비틀거리게 하기", "Staggering blow"),
            SpecialAttack::Dropkick => self.text("날아차기", "Dropkick"),
            SpecialAttack::Execute => self.text("처형", "Execute"),
            SpecialAttack::Grab => self.text("붙잡기", "Grab"),
            SpecialAttack::Bite => self.text("물기", "Bite"),
            SpecialAttack::Scratch => self.text("할퀴기", "Scratch"),
            SpecialAttack::Shriek => self.text("비명", "Shriek"),
            SpecialAttack::ShriekAlert => self.text("경보 비명", "Wail"),
            SpecialAttack::Howl => self.text("울부짖기", "Howl"),
            SpecialAttack::Rattle => self.text("방울 소리", "Rattle"),
            SpecialAttack::Acid => self.text("산성 침", "Acid spit"),
            SpecialAttack::AcidAccurate => self.text("산성액 조준 사격", "Aimed acid"),
            SpecialAttack::SpitSap => self.text("수액 발사", "Spit sap"),
            SpecialAttack::AcidBarf => self.text("산성 구토", "Acid barf"),
            SpecialAttack::Smash => self.text("후려치기", "Smash"),
        }
    }
}

impl View {
    pub(super) fn tactics_feedback(
        &self,
        game: &Mission,
        place: impl Into<Place>,
    ) -> Option<String> {
        use TacticsAction::*;
        let place = place.into();
        let width = place.width();
        let tr = |ko, en| self.language.text(ko, en);
        let w = &game.world;
        // The log tells of the attacks itself, and conditions are no events.
        let live = place != Place::Log;
        let mut text = if live {
            self.language.conditions(game)
        } else {
            Vec::new()
        };
        if let Some(report) = game.campaign.as_ref()?.tactics_report {
            let action = match report.action {
                Escape if report.complete => tr("탈출 성공", "Broke free"),
                Escape => tr("탈출 실패", "Still held"),
                Pulp => tr("시체 파괴", "Corpse pulped"),
                Butcher if report.ruined => {
                    tr("서투른 솜씨로 시체를 못 쓰게 만듦", "You ruined the body")
                }
                Butcher if report.complete && report.products == 0 && w.yields_enabled() => {
                    tr("도축했지만 건진 것이 없음", "Butchered, nothing usable")
                }
                Butcher if report.complete => tr("도축 완료", "Butchered"),
                Study if report.complete => tr("무술 습득", "Style learned"),
                Butcher => tr("도축 작업 중단", "Interrupted butchering"),
                Study => tr("무술 익히기 작업 중단", "Interrupted study"),
                Style => w.martial_style().map_or(tr("무술없음", "No style"), |s| {
                    self.language.style_name(w.map().catalog(), &s.id)
                }),
                WeaponAttack => w
                    .selected_weapon_attack()
                    .map_or(tr("자동 선택", "Auto select"), |a| a.id.as_str()),
                Technique if w.automatic_techniques() => tr("기술 자동 선택", "Auto technique"),
                Technique => w
                    .active_technique()
                    .map_or(tr("기본 공격", "Basic attack"), |t| {
                        self.language.technique_name(w.map().catalog(), &t.id)
                    }),
            };
            text.push(format!("{action}  {}s", seconds(report.moves)));
            if report.products != 0 {
                text.push(format!("{} {}", tr("획득", "Products"), report.products));
            }
            if report.failed != 0 {
                let lost = tr("건지지 못한 부위", "Parts lost");
                text.push(format!("{lost} {}", report.failed));
            }
            if report.mourned {
                text.push(
                    tr(
                        "마음이 무겁습니다. 의욕 -50",
                        "This will haunt you. Morale -50",
                    )
                    .to_owned(),
                );
            }
        }
        if let Some(reaction) = w.last_counter().filter(|_| live) {
            let name = self
                .language
                .technique_name(w.map().catalog(), &reaction.id);
            text.push(format!("{} {name}", tr("반격", "Counter")));
        }
        let pursuing = w.approaching_monsters();
        if live && pursuing > 0 {
            text.push(format!("{} {pursuing}", tr("추격 중", "Pursuers")));
        }
        if let Some(attack) = w.last_special_attack().filter(|_| live) {
            text.push(self.language.special(attack).to_owned());
        }
        if live {
            let name = |id: &str| self.enemy(game, ZombieKind::Dynamic(id)).2.to_owned();
            text.extend(attack_rows(self.language, name, w.attack_notices()));
        }
        // A part that does not fit falls away whole.
        while w.yields_enabled() && text.len() > 1 && text.join("  ").width() > width {
            text.pop();
        }
        (!text.is_empty()).then(|| fit_name(&text.join("  "), width))
    }

    pub(super) fn tactics_panel(&self, session: &Session, cols: u16, rows: u16) -> Vec<String> {
        use TacticsPage::*;
        let game = &session.mission;
        let world = &game.world;
        let menu = session.tactics;
        let tr = |ko, en| self.language.text(ko, en);
        let width = usize::from(cols.saturating_sub(3));
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let title = format!(
            "{} / {}    {}",
            tr("전술", "TACTICS"),
            self.language.tactic(menu.page),
            tr("일시 정지", "PAUSED")
        );
        let mut lines = vec![
            self.paint(AMBER, line(&title)),
            line(if world.weapon_attacks_enabled() {
                tr(
                    "V 위협  C 시체  S 무술  T 기술  M 교재  W 무기",
                    if width < 61 {
                        "V threats C bodies S styles T tech M books W weapons"
                    } else {
                        "V threats C corpses S styles T techniques M manuals W weapons"
                    },
                )
            } else {
                tr(
                    "V 위협  C 시체  S 무술  T 기술  M 교재",
                    "V threats C corpses S styles T techniques M manuals",
                )
            }),
        ];
        // A web does not hide a grab. G tears the web first.
        let mut holds = Vec::new();
        if world.webbed() > 0 {
            holds.push(format!(
                "{} ×{}   {} -{}",
                tr("거미줄에 덮임", "Webbed"),
                world.webbed(),
                tr("속도", "Speed"),
                world.web_speed_penalty()
            ));
        }
        if world.mount_webbed() > 0 {
            let label = tr("탈것 거미줄", "Mount web");
            holds.push(format!("{label} ×{}", world.mount_webbed()));
        }
        if world.grabbed() {
            let label = tr("붙잡힘", "Grabbed");
            holds.push(format!("{label} {}", world.grabbers().count()));
        }
        lines.push(if holds.is_empty() {
            self.paint(MINT, line(tr("붙잡히지 않음", "Free to move")))
        } else {
            holds.push(tr("G 탈출 시도", "G attempt escape").into());
            self.paint(DANGER, line(&holds.join("   ")))
        });
        if menu.page != Effects {
            for condition in technique_details(&self.language.conditions(game), width) {
                lines.push(self.paint(DANGER, line(&condition)));
            }
        }
        let data = world.map().catalog();
        let style = world
            .martial_style()
            .map_or(tr("무술없음", "No style"), |s| {
                self.language.style_name(data, &s.id)
            });
        let move_id = if world.automatic_techniques() {
            tr("기술 자동 선택", "Auto technique")
        } else {
            world
                .active_technique()
                .map_or(tr("기본 공격", "Basic attack"), |t| {
                    self.language.technique_name(data, &t.id)
                })
        };
        if let Some(t) = world
            .selected_technique()
            .filter(|_| world.martial_techniques_enabled() && world.active_technique().is_none())
        {
            lines.push(line(&format!(
                "{style}   {} {}",
                tr("대기 중", "Inactive"),
                self.language.technique_name(data, &t.id)
            )));
        } else {
            lines.push(line(&format!("{style}   {move_id}")));
        }
        let buffs = world.martial_buffs();
        if !buffs.is_empty() {
            let names = buffs
                .iter()
                .map(|b| {
                    let bname = self.language.buff_name(data, b.id);
                    match b.remaining {
                        Some(moves) => format!("{bname} ×{} {}s", b.stacks, seconds(moves)),
                        None => bname.to_owned(),
                    }
                })
                .collect::<Vec<_>>()
                .join("  ");
            lines.push(self.paint(
                MINT,
                line(&format!("{}  {names}", tr("무술 효과", "Style buffs"))),
            ));
        }
        if menu.page == Styles {
            if menu.style_info {
                // Leave room for the complete description on the smallest screen.
                lines.truncate(2);
            } else {
                // Keep the picker and its footer visible even with many active effects.
                lines.truncate(usize::from(rows).saturating_sub(14));
                lines.push(self.paint(
                    AMBER,
                    line(tr(
                        "무술 선택   [F1] 자세한 정보",
                        "Select a style.   Press [F1] for more info.",
                    )),
                ));
                let stats = world
                    .controlled_companion()
                    .map(|body| body.stats)
                    .or_else(|| world.effective_attributes())
                    .or_else(|| game.character().map(|p| p.stats));
                if let Some(st) = stats {
                    let summary = if self.language.korean() {
                        format!(
                            "근력: {}, 민첩: {}, 지각: {}, 지능: {}",
                            st.strength, st.dexterity, st.perception, st.intelligence
                        )
                    } else {
                        format!(
                            "STR: {}, DEX: {}, PER: {}, INT: {}",
                            st.strength, st.dexterity, st.perception, st.intelligence
                        )
                    };
                    lines.push(line(&summary));
                }
                lines.push(line(&format!(
                    "{} {:3}",
                    tr("기본 맨손 피해:", "Base empty-handed damage:"),
                    world.empty_hand_base_damage()
                )));
                lines.push(line(&format!(
                    "{} {:4.1}",
                    tr("유효 회피 수치:", "Effective dodge rating:"),
                    world.effective_dodge()
                )));
            }
        }
        let mut description = Vec::new();
        let mut choices = Vec::new();
        let mut details = Vec::new();
        let help = match menu.page {
            Effects => {
                for (i, effect) in world
                    .native_modifiers()
                    .filter(|e| !effects::is_hidden(e.id))
                    .enumerate()
                {
                    // The part is in the row, so that the rows of one effect
                    // on several parts can be told apart.
                    let part = (effect.part != "num_bp")
                        .then(|| effects::part(self.language, effect.part));
                    choices.push(format!(
                        "{} ×{}  {}{}s",
                        effects::name(self.language, effect.id, effect.intensity),
                        effect.intensity,
                        part.map_or(String::new(), |part| format!("{part}  ")),
                        seconds(effect.remaining_moves)
                    ));
                    if i == menu.index {
                        let resistance = if effect.resisted {
                            tr("내성 적용", "Resisted")
                        } else {
                            tr("일반", "Normal")
                        };
                        let part = part.unwrap_or_else(|| tr("전신", "Whole body"));
                        details.push(format!("{part}  {resistance}"));
                        let [hit, dodge] = world.modifier_fight(effect);
                        for (label, value) in [
                            (tr("힘", "STR"), effect.strength),
                            (tr("민첩", "DEX"), effect.dexterity),
                            (tr("지각", "PER"), effect.perception),
                            (tr("지능", "INT"), effect.intelligence),
                            (tr("속도", "Speed"), effect.speed),
                            (tr("명중", "Hit"), hit),
                            (tr("회피", "Dodge"), dodge),
                        ] {
                            if value != 0 {
                                details.push(format!("{label}{value:+}"));
                            }
                        }
                        let symptoms = world.modifier_symptoms(effect);
                        if !symptoms.is_empty() {
                            let names = symptoms
                                .into_iter()
                                .map(|s| self.language.symptom(s))
                                .collect::<Vec<_>>()
                                .join("/");
                            details.push(format!("{} {names}", tr("발생 가능", "Possible")));
                        }
                    }
                }
                let base_count = world
                    .native_modifiers()
                    .filter(|e| !effects::is_hidden(e.id))
                    .count();
                let relic_effects = effects::extra_relic_effects(world);
                let relic_count = relic_effects.len();
                for (j, (id, intensity)) in relic_effects.into_iter().enumerate() {
                    let i = base_count + j;
                    choices.push(format!(
                        "{} ×{intensity}",
                        effects::relic_name(self.language, world.map().catalog(), &id, intensity)
                    ));
                    if i == menu.index {
                        details.push(
                            tr("전신  유물 지속 효과", "Whole body  Relic effect").to_owned(),
                        );
                    }
                }
                for (k, (id, intensity, secs)) in
                    effects::extra_spell_effects(world, world.map().catalog())
                        .into_iter()
                        .enumerate()
                {
                    let i = base_count + relic_count + k;
                    choices.push(format!(
                        "{} ×{intensity} {secs}s",
                        effects::relic_name(self.language, world.map().catalog(), id, intensity)
                    ));
                    if i == menu.index {
                        details.push(format!(
                            "{}  {}s",
                            tr("전신  주문 효과", "Whole body  Spell effect"),
                            secs
                        ));
                    }
                }
                if world.grabbed() {
                    let hint = if game.scenario_world() {
                        tr("붙잡힘! (g 탈출)", "Grabbed! (g to break free)")
                    } else {
                        tr("붙잡힘! (@ → G 탈출)", "Grabbed! (@ → G break free)")
                    };
                    choices.push(hint.to_owned());
                }
                if let Some(injuries) = world.injuries() {
                    for (part, state) in injuries.parts() {
                        let part_name = self.language.body_part(part);
                        if state.bitten {
                            choices
                                .push(format!("{}  {part_name}", tr("교상(물림)", "Bite wound")));
                        }
                        if state.infected {
                            choices.push(format!("{}  {part_name}", tr("감염", "Infected")));
                        }
                        if state.bleeding > 0 {
                            choices.push(format!(
                                "{} ×{}  {part_name}",
                                tr("출혈", "Bleeding"),
                                state.bleeding
                            ));
                        }
                    }
                }
                tr(
                    "지속 시간과 내성을 반영한 능력치 변화",
                    "Duration and modifiers after resistance",
                )
            }
            Threats => {
                let player = world.player();
                for (i, m) in TacticsMenu::visible(world).into_iter().enumerate() {
                    let dx = i32::from(m.position.x) - i32::from(player.x);
                    let dy = i32::from(m.position.y) - i32::from(player.y);
                    let dist = dx.abs().max(dy.abs());
                    let ns = if dy < 0 {
                        "N"
                    } else if dy > 0 {
                        "S"
                    } else {
                        ""
                    };
                    let ew = if dx < 0 {
                        "W"
                    } else if dx > 0 {
                        "E"
                    } else {
                        ""
                    };
                    let bearing = if ns.is_empty() && ew.is_empty() {
                        "@".to_owned()
                    } else {
                        format!("{ns}{ew} {dist}")
                    };
                    choices.push(format!(
                        "{bearing} ({},{}) {} HP  {}",
                        m.position.x,
                        m.position.y,
                        m.hp,
                        self.live_monster(game, m).2
                    ));
                    if i == menu.index {
                        let blind = m.native_blind_moves(world.elapsed_moves());
                        let states = world.monster_conditions(m);
                        let timed = states.iter().any(|s| {
                            s.kind == crt_core::MonsterCondition::Blind && s.remaining_moves > blind
                        });
                        if blind > 0 && !timed {
                            details.push(format!("{} {}s", tr("눈멂", "Blind"), seconds(blind)));
                        }
                        for state in states {
                            // The longer of the two blindnesses is enough.
                            if state.kind == crt_core::MonsterCondition::Blind
                                && blind >= state.remaining_moves
                                && blind > 0
                            {
                                continue;
                            }
                            details.push(self.language.monster_state(state));
                        }
                        if let Some(binding) = m.bound() {
                            details.push(self.language.bond(binding));
                        }
                        if m.webbed() > 0 {
                            details.push(format!(
                                "{} ×{}",
                                tr("거미줄에 덮임", "Webbed"),
                                m.webbed()
                            ));
                        }
                        if let Some(speed) = m.native_speed().or_else(|| m.offspring_speed()) {
                            let mut summary = format!("{} {speed}", tr("속도", "Speed"));
                            if m.bleed_seconds > 0 {
                                summary.push_str(&format!(
                                    "   {} ×{} {}s",
                                    tr("출혈", "Bleed"),
                                    m.bleeding,
                                    m.bleed_seconds
                                ));
                            }
                            lines.push(line(&summary));
                        }
                        if world.advanced_tactics_enabled() {
                            if m.armed() {
                                details.push(tr("무장", "Armed").into());
                            }
                            if m.disarmed() {
                                details.push(tr("무장해제됨", "Disarmed").into());
                            }
                            for (name, until) in [
                                (tr("불붙음", "On fire"), m.burning_until()),
                                (tr("기절함", "Stunned"), m.stunned_until()),
                                (tr("넘어짐", "Down"), m.down_until()),
                                (tr("수액 뒤덮임", "Sap-coated"), m.sap_until()),
                            ] {
                                if until > world.elapsed_moves() {
                                    details.push(format!(
                                        "{name} {}s",
                                        seconds(until - world.elapsed_moves())
                                    ));
                                }
                            }
                            if let Some(p) = m.rally_destination(world.elapsed_moves()) {
                                details.push(format!("{} ({},{})", tr("집결", "Rally"), p.x, p.y));
                            }
                        }
                        if let Some(until) = m.retreat_until() {
                            if until > world.elapsed_moves() {
                                details.push(format!(
                                    "{} {}s",
                                    tr("물러남", "Falling back"),
                                    seconds(until - world.elapsed_moves())
                                ));
                            }
                        }
                        if let Some(furniture) = world.climbing(m) {
                            details.push(
                                if furniture {
                                    tr("장애물 넘는 중", "Climbing over")
                                } else {
                                    tr("울타리 넘는 중", "Climbing over")
                                }
                                .into(),
                            );
                        }
                        if world.burrowed(m) {
                            details.push(tr("땅속", "Burrowed").into());
                        }
                        for clock in world.named_attack_clocks(m) {
                            let name = self.language.text(&clock.name.ko, &clock.name.en);
                            details.push(if clock.off {
                                format!("{name} {}", tr("비활성", "Disabled"))
                            } else {
                                format!("{name} {}s", seconds(clock.left))
                            });
                        }
                        if let Some(def) = world.monster_definition(m.kind) {
                            for (&attack, _) in def.tactics.available_with_projectiles(
                                world.advanced_tactics_enabled(),
                                world.combat_effects_enabled(),
                                world.native_companion_actions_enabled(),
                            ) {
                                if m.special_disabled(attack) {
                                    details.push(format!(
                                        "{} {}",
                                        self.language.special(attack),
                                        tr("비활성", "Disabled")
                                    ));
                                    continue;
                                }
                                let left = m
                                    .special_ready_at(attack)
                                    .unwrap_or(0)
                                    .saturating_sub(world.elapsed_moves());
                                details.push(format!(
                                    "{} {}s",
                                    self.language.special(attack),
                                    seconds(left)
                                ));
                            }
                        }
                    }
                }
                tr(
                    "특수공격 재사용 대기 · G 붙잡기 탈출",
                    "Special cooldowns in seconds · G break free",
                )
            }
            Corpses => {
                for c in TacticsMenu::bodies(world) {
                    let state = if c.pulped {
                        tr("파괴됨", "Pulped").to_owned()
                    } else if let Some(at) = c.revive_at {
                        format!(
                            "{} {}s",
                            tr("부활", "Revive"),
                            seconds(at.saturating_sub(world.elapsed_moves()))
                        )
                    } else {
                        tr("부활 불가", "Inert").to_owned()
                    };
                    let age = c.age_seconds.map_or_else(String::new, |age| {
                        if c.rotten() {
                            format!(" · {}", tr("부패", "Rotten"))
                        } else {
                            format!(" · {} {}%", tr("부패도", "Rot"), age * 100 / 86_400)
                        }
                    });
                    choices.push(format!(
                        "({},{}) {state}{age}   {}",
                        c.position.x,
                        c.position.y,
                        self.actor(game, &Combatant::Monster(c.monster.clone()))
                    ));
                }
                if world.yields_enabled() {
                    if let Some(c) = TacticsMenu::bodies(world).get(menu.index) {
                        let state = match c.damage_level() {
                            _ if c.gibbed => tr("산산조각 남", "torn apart"),
                            0 => tr("온전함", "intact"),
                            1 => tr("멍듦", "bruised"),
                            2 => tr("훼손됨", "mutilated"),
                            3 => tr("심하게 훼손됨", "badly mutilated"),
                            _ => tr("짓이겨짐", "pulped"),
                        };
                        let mut text = format!("{}: {state}", tr("상태", "Condition"));
                        if world.human_remains(c.slot) {
                            text += &format!(" · {}", tr("사람의 시체", "human remains"));
                        }
                        details.push(text);
                        let carved = c.carved();
                        let mut cut = Vec::new();
                        if carved.badly_dressed() {
                            cut.push(tr("손질 실패", "Badly dressed").to_owned());
                        } else if carved.is_dressed() {
                            cut.push(tr("손질됨", "Dressed").to_owned());
                        }
                        if carved.part_skinned() {
                            cut.push(tr("가죽 없음", "Skinned").to_owned());
                        }
                        if let Some(left) = carved.quarters_left() {
                            cut.push(format!("{} {left}/4", tr("남은 조각", "Quarters")));
                        }
                        if !cut.is_empty() {
                            details.push(cut.join(" · "));
                        }
                    }
                    let butcher_q = self.language.named(
                        world.map().catalog(),
                        crt_core::Named::Quality,
                        "BUTCHER",
                    );
                    let level = game.recipes().and_then(|r| world.butcher_level(r).ok());
                    details.push(match level {
                        Some(Some(quality)) => {
                            format!("{}   {butcher_q} {quality}", tr("도구", "Tool"))
                        }
                        Some(None) => format!("{}   {}", tr("도구", "Tool"), tr("발톱", "Claws")),
                        None => tr(
                            "손이 닿는 도축 도구가 없습니다.",
                            "No butcher tool in reach.",
                        )
                        .into(),
                    });
                } else {
                    let butcher_q = self.language.named(
                        world.map().catalog(),
                        crt_core::Named::Quality,
                        "BUTCHER",
                    );
                    let best = game.recipes().and_then(|r| {
                        world
                            .instances()
                            .filter(|it| it.position.is_none())
                            .filter_map(|it| {
                                r.quality(world.item_id(it.kind), "BUTCHER")
                                    .map(|q| (q, it.id))
                            })
                            .max()
                    });
                    details.push(best.map_or_else(
                        || {
                            tr(
                                "도축 도구를 소지해야 합니다.",
                                "Carry a tool with butchering quality.",
                            )
                            .into()
                        },
                        |(quality, id)| {
                            format!("{} #{id}   {butcher_q} {quality}", tr("도구", "Tool"))
                        },
                    ));
                }
                if world.butchery_methods_enabled() {
                    tr(
                        "X 파괴하여 부활 방지   B 해체 방법",
                        "X pulp to prevent revival   B ways to butcher",
                    )
                } else {
                    tr(
                        "X 파괴하여 부활 방지   B 도축",
                        "X pulp to prevent revival   B butcher",
                    )
                }
            }
            Styles => {
                let none = data.martial_style("style_none");
                let label = none.map_or(tr("무술없음", "No style"), |s| {
                    self.language.style_name(data, &s.id)
                });
                choices.push(label.to_owned());
                let mut highlighted = none;
                for s in world.known_styles() {
                    let style_label = self.language.style_name(data, &s.id);
                    choices.push(format!(
                        "{style_label}  {} {}",
                        tr("기술", "Techniques"),
                        s.techniques.len()
                    ));
                    if choices.len() == menu.index + 1 {
                        highlighted = Some(s);
                    }
                }
                if let Some(s) = highlighted {
                    let desc = self.language.creation_description(
                        "style",
                        &s.description,
                        s.description_context.as_deref(),
                        false,
                    );
                    description
                        .extend(desc.lines().flat_map(|row| super::panels::wrap(row, width)));
                    if world.martial_conditions_enabled() && s.force_unarmed {
                        details.push(
                            tr("무기를 든 채 맨손 공격", "Fight unarmed while wielding").into(),
                        );
                    }
                    if world.martial_techniques_enabled() {
                        for (allowed, cbm, name) in [
                            (
                                s.arm_block_with_bio_armor_arms,
                                "bio_armor_arms",
                                tr("팔 장갑", "Arm plating"),
                            ),
                            (
                                s.leg_block_with_bio_armor_legs,
                                "bio_armor_legs",
                                tr("다리 장갑", "Leg plating"),
                            ),
                        ] {
                            if allowed {
                                details.push(format!(
                                    "{name} {}",
                                    if world.has_bionic(cbm) {
                                        tr("장착", "installed")
                                    } else {
                                        tr("필요", "needed")
                                    }
                                ));
                            }
                        }
                    }
                    if let Some(level) = s.arm_block.filter(|&n| n <= 10) {
                        details.push(format!("{} {level}", tr("팔 막기", "Arm block")));
                    }
                    if let Some(level) = s.leg_block.filter(|&n| n <= 10) {
                        details.push(format!("{} {level}", tr("다리 막기", "Leg block")));
                    }
                    if menu.style_info {
                        let techniques = s
                            .techniques
                            .iter()
                            .filter_map(|id| data.technique(id))
                            .filter(|t| !t.name.is_empty() && t.name != t.id)
                            .map(|t| self.language.technique_name(data, &t.id))
                            .collect::<Vec<_>>();
                        if !techniques.is_empty() {
                            let names =
                                format!("{}   {}", tr("기술", "Techniques"), techniques.join(", "));
                            description.extend(super::panels::wrap(&names, width));
                        }
                    }
                }
                if menu.style_info {
                    lines.push(self.paint(
                        AMBER,
                        line(&format!(
                            "{}   {}",
                            tr("무술 정보", "Style details"),
                            choices[menu.index]
                        )),
                    ));
                    description.extend(super::panels::wrap(tr(
                        "맨손 유지를 켜면 직접 지시해야만 손에 물건을 듭니다.",
                        "Keep hands free prevents wielding items unless you explicitly choose to.",
                    ), width));
                    tr(
                        "F1 / Esc / Enter 무술 목록으로",
                        "F1 / Esc / Enter return to styles",
                    )
                } else {
                    tr(
                        ". 무술 선택 · 변경 시 공격 기술 초기화",
                        ". select style and reset the active attack",
                    )
                }
            }
            Techniques => {
                let data = world.map().catalog();
                choices.push(tr("기본 공격", "Basic attack").into());
                for t in world.technique_choices() {
                    let locked = world.martial_techniques_enabled()
                        && !world.available_techniques().any(|ready| ready.id == t.id);
                    let critical_counter = world.technique_checks_enabled()
                        && t.permits_counter(true)
                        && !t.permits_counter(false);
                    let kind = if critical_counter {
                        tr("치명타 반격", "Critical counter")
                    } else if locked {
                        tr("조건 미충족", "Locked")
                    } else if world.martial_selection_enabled() && t.selection.miss_recovery {
                        tr("빗나감 회복", "Miss recovery")
                    } else if t.dodge_counter {
                        tr("회피 반격", "Dodge counter")
                    } else if t.block_counter {
                        tr("막기 반격", "Block counter")
                    } else if t.grab_break {
                        tr("탈출", "Grip break")
                    } else {
                        tr("공격", "Attack")
                    };
                    let tech_label = self.language.technique_name(data, &t.id);
                    choices.push(format!("{kind}  {tech_label}"));
                    if menu.index + 1 == choices.len() {
                        if world.martial_techniques_enabled() {
                            let req = &t.requirements;
                            if world.martial_conditions_enabled() && t.force_unarmed {
                                details.push(tr("무기 피해 제외", "No weapon damage").into());
                            }
                            if critical_counter {
                                details.push(
                                    tr("일반 반격에서 제외", "Unavailable on ordinary counters")
                                        .into(),
                                );
                            }
                            if world.technique_checks_enabled() && t.effects.disarm {
                                details
                                    .push(tr("무장한 적 필요", "Requires an armed target").into());
                                if t.effects.take_weapon {
                                    details.push(
                                        tr(
                                            "맨손 공격으로 무기 빼앗기",
                                            "Snatch with an unarmed strike",
                                        )
                                        .into(),
                                    );
                                }
                            }
                            if locked && !critical_counter && t.unarmed > 0 {
                                details.push(format!(
                                    "{} {}",
                                    tr("비무장전투", "Unarmed"),
                                    t.unarmed
                                ));
                            }
                            if locked && !critical_counter && t.melee > 0 {
                                details.push(format!("{} {}", tr("근접전투", "Melee"), t.melee));
                            }
                            for buff in &req.req_buffs {
                                let buff_label = self.language.buff_name(data, buff);
                                details
                                    .push(format!("{} {buff_label}", tr("필요 효과", "Requires")));
                            }
                            if req.wall_adjacent {
                                details.push(
                                    if world.martial_conditions_enabled() {
                                        tr("통과할 수 없는 칸 옆", "Beside an impassable tile")
                                    } else {
                                        tr("벽 옆에서", "Beside wall")
                                    }
                                    .into(),
                                );
                            }
                            if req.downed_target {
                                details.push(tr("넘어진 적", "Downed target").into());
                            }
                            if req.stunned_target {
                                details.push(tr("기절한 적", "Stunned target").into());
                            }
                            for (&kind, n) in &req.weapon_damage_requirements {
                                details.push(format!("{} {n}+", self.language.damage_type(kind)));
                            }
                            if !req.weapon_categories_allowed.is_empty() {
                                details.push(format!(
                                    "{} {}",
                                    tr("무기", "Weapon"),
                                    req.weapon_categories_allowed
                                        .iter()
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join("/")
                                ));
                            }
                        }
                        if world.advanced_tactics_enabled() {
                            let e = t.effects;
                            if let Some(area) = e.area {
                                details.push(
                                    match area {
                                        crt_core::AttackArea::Wide => tr("넓게 베기", "Wide"),
                                        crt_core::AttackArea::Spin => tr("회전", "Spin"),
                                        crt_core::AttackArea::Impale => tr("관통", "Impale"),
                                    }
                                    .into(),
                                );
                            }
                            if e.critical_only
                                && !(world.martial_selection_enabled() && t.selection.crit_ok)
                            {
                                details.push(tr("치명타 시", "Critical hits only").into());
                            }
                            if e.disarm {
                                details.push(tr("무장 해제", "Disarm").into());
                            }
                            for (name, n) in [
                                (tr("기절", "Stun"), e.stun),
                                (tr("넘어뜨리기", "Trip"), e.down),
                            ] {
                                if n > 0 {
                                    details.push(format!("{name} {n}s"));
                                }
                            }
                        }
                        if world.martial_selection_enabled() {
                            if t.selection.miss_recovery {
                                details
                                    .push(tr("빗나가면 시간 절반", "Half time on a miss").into());
                            } else if !t.selection.defensive {
                                if !t.effects.critical_only && !t.selection.crit_ok {
                                    details.push(tr("일반 명중 시", "Normal hits only").into());
                                }
                                let n = t.selection.weighting;
                                if n < 0 {
                                    details.push(format!(
                                        "{} 1/{}",
                                        tr("자동 확률", "Auto chance"),
                                        n.unsigned_abs()
                                    ));
                                } else if n > 1 {
                                    details.push(format!("{} {n}", tr("가중치", "Weight")));
                                }
                            }
                        }
                        if world.throws_by_impact() && t.knockback > 0 {
                            let mut parts = Vec::new();
                            if t.push.powerful {
                                parts.push(tr("강한 밀치기", "Hard throw").to_owned());
                            }
                            if t.push.controlled {
                                parts.push(tr("3초 이상 넘어짐", "Falls 3 s or more").to_owned());
                            }
                            if t.push.spread > 0 {
                                parts.push(format!(
                                    "{} ±{}",
                                    tr("방향", "Direction"),
                                    t.push.spread
                                ));
                            }
                            if t.push.follow {
                                parts.push(tr("따라 들어감", "You follow").to_owned());
                            }
                            if !parts.is_empty() {
                                details.push(parts.join("  "));
                            }
                        }
                        if critical_counter {
                            continue;
                        }
                        details.push(if world.technique_is_attack(t) {
                            format!(
                                "{} {}%  {} {}",
                                tr("시간", "Cost"),
                                t.cost_percent,
                                tr("밀치기", "Knockback"),
                                if world.throws_by_impact() {
                                    t.throw_range()
                                } else {
                                    t.knockback
                                }
                            )
                        } else {
                            tr("조건이 맞으면 자동 발동", "Automatic when eligible").into()
                        });
                    }
                }
                if world.martial_selection_enabled() {
                    choices.push(tr("기술 자동 선택", "Auto technique").into());
                    if menu.index + 1 == choices.len() {
                        details.push(
                            tr(
                                "적중 후 조건과 가중치로 선택",
                                "Weighted choice after a hit",
                            )
                            .into(),
                        );
                        let ids = world
                            .weapon_techniques()
                            .map(|t| self.language.technique_name(data, &t.id))
                            .collect::<Vec<_>>();
                        if !ids.is_empty() {
                            details.push(format!("{} {}", tr("무기", "Weapon"), ids.join("/")));
                        }
                    }
                    tr(
                        ". 선택 · 1 기본 공격 · 마지막 행 자동 선택",
                        ". select · 1 basic attack · last row auto",
                    )
                } else {
                    tr(
                        ". 공격 선택 · 무기와 실력에 따라 달라집니다.",
                        ". choose attack · depends on weapon and skill",
                    )
                }
            }
            Weapons => {
                let selected = world.selected_weapon_attack();
                if world.force_unarmed() {
                    details.push(tr("인접 공격은 맨손으로", "Unarmed at close range").into());
                }
                let marker = |active| if active { "*" } else { " " };
                choices.push(format!(
                    "{} {}",
                    marker(selected.is_none()),
                    tr("자동 선택", "Auto select")
                ));
                let reach = u16::from(world.reach());
                for a in world.weapon_attacks() {
                    let min = a.min_range.max(1);
                    let max = a.max_range.unwrap_or(reach).min(reach);
                    let range = if min == max {
                        min.to_string()
                    } else {
                        format!("{min}–{max}")
                    };
                    choices.push(format!(
                        "{} {}  {} {range}  {} {:+}",
                        marker(selected == Some(a)),
                        a.id,
                        tr("거리", "Range"),
                        tr("명중", "Hit"),
                        a.to_hit
                    ));
                    if menu.index + 1 == choices.len() {
                        let damage = world.weapon_attack_damage(&a.id).unwrap_or_default();
                        let rows = damage
                            .into_iter()
                            .map(|row| {
                                let kind = self.language.damage_type(row.kind);
                                let pen = a.unit(row.kind).map_or(0, |u| u.penetration);
                                if pen > 0 {
                                    format!("{kind} {} ({} {pen})", row.raw, tr("방어 관통", "AP"))
                                } else {
                                    format!("{kind} {}", row.raw)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("  ");
                        details.push(format!("{}  {rows}", tr("예상 피해", "Est. damage")));
                    }
                }
                if choices.len() == 1 {
                    details.push(
                        tr(
                            "현재 무기에 별도 공격이 없습니다.",
                            "No named attacks on this weapon.",
                        )
                        .into(),
                    );
                } else if menu.index == 0 {
                    details.push(
                        tr(
                            "거리와 적 방어력에 따라 공격을 고릅니다.",
                            "Choose by distance and enemy armor.",
                        )
                        .into(),
                    );
                }
                details.push(format!(
                    "{} {}s  {} {}",
                    tr("시간", "Cost"),
                    seconds(u64::from(world.elapsed_cost(world.attack_cost()))),
                    tr("지구력", "Stamina"),
                    world.stamina_cost()
                ));
                tr(
                    ". 선택 · * 사용 중 · 사거리 밖에서는 공격 불가",
                    ". select · * active · attacks must be in range",
                )
            }
            Manuals => {
                if world.cannot_read_small() {
                    let warning = tr(
                        "돋보기가 없으면 읽을 수 없습니다.",
                        "You need reading glasses to read.",
                    );
                    details.push(warning.into());
                }
                let data = world.map().catalog();
                for it in TacticsMenu::manuals(world) {
                    let def = world.item_definition(it.kind).expect("book");
                    let id = def.martial_art.as_deref().expect("manual");
                    let style_label = self.language.style_name(data, id);
                    choices.push(format!(
                        "#{}  {}  {style_label}",
                        it.id,
                        self.instance_name(game, it)
                    ));
                    if menu.index + 1 == choices.len() {
                        details.push(if world.known_styles().any(|s| s.id == id) {
                            tr("이미 습득", "Already known").into()
                        } else {
                            let moves = u64::from(def.study_minutes.unwrap_or(10))
                                * u64::from(world.lit_reading_minute(0));
                            let label = tr("학습 시간", "Study time");
                            if moves % 6000 == 0 {
                                format!("{label} {} min", moves / 6000)
                            } else {
                                format!("{label} {} s", moves.div_ceil(100))
                            }
                        });
                    }
                }
                tr(
                    ". 소지한 교재로 무술 학습 · 중단 시 재시도",
                    ". study a carried manual · retry if interrupted",
                )
            }
        };
        let count = choices.len();
        let selection = format!(
            "{} {}/{}",
            tr("선택", "Selection"),
            if count == 0 { 0 } else { menu.index + 1 },
            count
        );
        if menu.page == Styles {
            let hands = if world.keep_hands_free() {
                tr("맨손 유지 (켜짐)", "Keep hands free (on)")
            } else {
                tr("맨손 유지 (꺼짐)", "Keep hands free (off)")
            };
            lines.push(self.paint(MINT, line(&format!("h {hands}     {selection}"))));
        } else {
            lines.push(self.paint(DIM, line(&selection)));
        }
        let full = matches!(menu.page, Threats | Effects)
            || menu.page == Techniques && world.martial_selection_enabled();
        // Each line about a body needs its own row.
        let bodies = menu.page == Corpses && world.yields_enabled();
        let details = if menu.page == Styles {
            let mut summary = technique_details(&details, width);
            summary.extend(description);
            // The surrounding HUD and footer each take three rows. Reserve
            // a highlighted choice on the picker, and all other space for F1.
            let reserved =
                6 + lines.len() + usize::from(menu.blocked) + usize::from(!menu.style_info);
            summary.truncate(usize::from(rows).saturating_sub(reserved));
            summary
        } else if full {
            technique_details(&details, width)
        } else if bodies {
            details
        } else {
            details.chunks(2).take(2).map(|p| p.join("   ")).collect()
        };
        let page = if full || menu.page == Styles {
            // The HUD and footer each use three rows.
            let reserved = 6 + lines.len() + details.len() + usize::from(menu.blocked);
            usize::from(rows).saturating_sub(reserved).max(1)
        } else {
            usize::from(rows.saturating_sub(if bodies { 16 } else { 15 })).max(1)
        };
        if choices.is_empty() {
            lines.push(line(tr("선택할 대상이 없습니다.", "No eligible entries.")));
        } else if !menu.style_info {
            for (i, label) in choices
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
        }
        lines.extend(details.iter().map(|detail| line(detail)));
        if menu.blocked {
            let text = if session.asks_about_remains() {
                tr(
                    "사람의 시체입니다. 그래도 훼손하려면 Y",
                    "Human remains. Press Y to desecrate them.",
                )
            } else {
                tr(
                    "조건을 확인하세요. 시간은 흐르지 않았습니다.",
                    "Action unavailable. No time spent.",
                )
            };
            lines.push(self.paint(DANGER, line(text)));
        }
        lines.push(self.paint(MINT, line(help)));
        lines.push(line(tr(
            "[ ] 페이지   J/K 또는 번호 선택   @/Esc 닫기",
            "[ ] tabs   J/K or number select   @/Esc close",
        )));
        lines.push(line(tr(
            "P 저장   R 재시작   Q 종료",
            "P save   R restart   Q quit",
        )));
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crt_core::AttackText;
    use std::borrow::Cow;

    fn text(ko: &'static str, en: &'static str) -> AttackText {
        AttackText {
            ko: Cow::Borrowed(ko),
            en: Cow::Borrowed(en),
        }
    }

    /// The HUD shows what named attacks did, newest first, in both
    /// languages, and the line cut to 56 and 80 columns keeps whole
    /// characters. The table has no real attack yet, so the notices are
    /// written by hand.
    #[test]
    fn notices_become_short_rows() {
        let fuse: &'static AttackText = Box::leak(Box::new(text("시험 도화선", "Test fuse")));
        let bang = text("쾅!", "Bang!");
        let notice = |attack, line| AttackNotice {
            attacker: "bomber",
            attack,
            name: fuse,
            line,
            subject: "bomber",
        };
        let notices = [
            notice("TEST_FUSE", None),
            notice("TEST_FUSE", None),
            notice("TEST_FUSE", Some(&bang)),
        ];
        let rows = |language, name: &'static str| {
            attack_rows(language, |_| name.to_owned(), notices.iter().copied())
        };
        let korean = rows(Language::Ko, "폭탄병");
        assert_eq!(korean, ["쾅!", "폭탄병: 시험 도화선 x2"]);
        let english = rows(Language::En, "Bomber");
        assert_eq!(english, ["Bang!", "Bomber: Test fuse x2"]);
        let dark = text("%s에게서 어둠이!", "Darkness from the %s!");
        let row = notice("TEST_FUSE", Some(&dark));
        let named = attack_rows(Language::En, |_| "Bomber".to_owned(), [row].into_iter());
        assert_eq!(named, ["Darkness from the Bomber!"]);
        for cols in [56, 80] {
            for parts in [&korean, &english] {
                let row = parts.join("  ");
                let long = [row.as_str(); 6].join("  ");
                let cut = fit_name(&long, cols - 2);
                assert!(cut.width() <= cols - 2);
                assert!(cut.starts_with(&parts[0]));
            }
        }
    }

    /// What: the `TACTICS / Styles` screen displays `STR/DEX/PER/INT` in BN
    /// order and the selected style's localized description. Why: #225 noted
    /// missing style-menu context compared to `character_martial_arts.cpp:107`.
    /// How: open `Styles` on a shelter session in both languages and check the
    /// rendered lines.
    #[test]
    fn styles_page_shows_stats_and_description() {
        let mut game = crate::client::tests::shelter();
        game.mode = crate::controls::Mode::Tactics;
        game.tactics.page = TacticsPage::Styles;
        let view_en = View {
            language: Language::En,
            color: false,
        };
        let en = view_en.tactics_panel(&game, 80, 24).join("\n");
        let stats = game
            .mission
            .world
            .effective_attributes()
            .or_else(|| game.mission.character().map(|p| p.stats))
            .expect("survivor stats");
        assert!(
            en.contains(&format!(
                "STR: {}, DEX: {}, PER: {}, INT: {}",
                stats.strength, stats.dexterity, stats.perception, stats.intelligence
            )),
            "{en}"
        );
        let view_ko = View {
            language: Language::Ko,
            color: false,
        };
        let ko = view_ko.tactics_panel(&game, 80, 24).join("\n");
        assert!(
            ko.contains(&format!(
                "근력: {}, 민첩: {}, 지각: {}, 지능: {}",
                stats.strength, stats.dexterity, stats.perception, stats.intelligence
            )),
            "{ko}"
        );
    }
}
