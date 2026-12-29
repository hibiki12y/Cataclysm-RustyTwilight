//! Food and metabolism appear only in worlds with survival needs enabled.
//! Keep effects and quantities tied to the selected physical item.

use crt_core::{
    Comfort, DoseDenial, DoseNote, DosePreview, FoodState, Freshness, Item, MealRefusal,
    MealWarning, Medicine, NeedDeath, Needs, Outcome, Outlook, World,
};
use unicode_width::UnicodeWidthStr;

use super::{fit_name, seconds, Language, View, AMBER, DANGER, DIM, MINT, SIDEBAR_COLS, WATER};

impl Language {
    pub(super) fn cause(self, death: NeedDeath) -> &'static str {
        match death {
            NeedDeath::Starvation => self.text(
                "굶주림으로 사망했습니다. R 재시작",
                "Died of starvation. R to restart.",
            ),
            NeedDeath::Dehydration => self.text(
                "탈수로 사망했습니다. R 재시작",
                "Died of dehydration. R to restart.",
            ),
            NeedDeath::Overdose => self.text(
                "약물 과다 복용으로 사망했습니다. R 재시작",
                "Died of an overdose. R to restart.",
            ),
            NeedDeath::Sepsis => self.text(
                "패혈증(감염)으로 사망했습니다. R 재시작",
                "Died of sepsis (infection). R to restart.",
            ),
        }
    }

    fn illness(self, needs: &Needs) -> &'static str {
        match (needs.sickness_seconds > 0, needs.parasites) {
            (true, true) => self.text("식중독·기생충", "Sick + parasites"),
            (true, false) => self.text("식중독", "Food poisoning"),
            (false, true) => self.text("기생충", "Parasites"),
            (false, false) if needs.infestation.is_some_and(|p| p.nausea_seconds > 0) => {
                self.text("메스꺼움", "Nausea")
            }
            (false, false) if needs.infestation.is_some_and(|p| p.blind_seconds > 0) => {
                self.text("일시적 눈멂", "Temporarily blind")
            }
            (false, false) if needs.disease.is_some_and(|d| d.recover_seconds > 0) => {
                self.text("회복 중", "Recovering")
            }
            (false, false) => self.text("질병 없음", "No illness"),
        }
    }

    pub(super) fn freshness(self, food: FoodState) -> String {
        let state = match food.freshness {
            Freshness::Stable => return self.text("장기 보관", "Shelf stable").into(),
            Freshness::Fresh => self.text("신선", "Fresh"),
            Freshness::Ordinary => self.text("보통", "Good"),
            Freshness::GoingBad => self.text("곧 상함", "Going bad"),
            Freshness::Rotten => return self.text("부패", "Rotten").into(),
        };
        let Some(left) = food.remaining_seconds() else {
            return format!("{state}  {}", self.text("부패 중지", "Paused"));
        };
        let time = if left >= 3_600 {
            format!("{}h {:02}m", left / 3_600, left / 60 % 60)
        } else {
            format!("{}m {:02}s", left / 60, left % 60)
        };
        format!("{state}  {time} {}", self.text("남음", "left"))
    }
}

impl View {
    pub(super) fn needs_hud(&self, n: &Needs) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let ill = n.ill();
        let thirsty = n.thirst >= 200;
        let starving =
            n.healthy_kcal > 0 && i64::from(n.stored_kcal) * 2 < i64::from(n.healthy_kcal);
        let hungry =
            n.healthy_kcal > 0 && i64::from(n.stored_kcal) * 10 < i64::from(n.healthy_kcal) * 7;
        let badge = if ill {
            Some((tr("질병", "Sick"), DANGER))
        } else if thirsty {
            Some((
                tr("탈수증", "Dehydrated"),
                if n.thirst > 240 { DANGER } else { AMBER },
            ))
        } else if starving {
            Some((tr("기아상태", "Starving"), DANGER))
        } else if hungry {
            Some((tr("배고픔", "Hungry"), AMBER))
        } else {
            None
        };
        let (text, color) = if let Some((label, color)) = badge {
            let mut text = format!(
                "{}{} {}{} {label}",
                tr("갈증", "T"),
                n.thirst,
                tr("피로", "F"),
                n.fatigue,
            );
            if text.width() > usize::from(SIDEBAR_COLS) {
                text = format!("T{} F{} {label}", n.thirst, n.fatigue);
            }
            (text, color)
        } else {
            let mut text = format!(
                "{} {}  {} {}",
                tr("갈증", "Thirst"),
                n.thirst,
                tr("피로", "Fatigue"),
                n.fatigue
            );
            if text.width() > usize::from(SIDEBAR_COLS) {
                // Four-digit thirst and fatigue fit when the fields share one space.
                text = text.replace("  ", " ");
            }
            (text, if n.speed_penalty() > 0 { DANGER } else { WATER })
        };
        self.paint(color, text)
    }

    pub(super) fn needs_hud_with_drugs(&self, n: &Needs, world: &World) -> String {
        let base = self.needs_hud(n);
        let drunk = world
            .native_modifiers()
            .any(|m| m.id == "drunk" && m.intensity > 0);
        let urgent = n.ill()
            || n.thirst >= 200
            || n.healthy_kcal > 0 && i64::from(n.stored_kcal) * 10 < i64::from(n.healthy_kcal) * 7;
        if !drunk || urgent {
            return base;
        }
        let tr = |ko, en| self.language.text(ko, en);
        let text = format!(
            "{}{} {}{} {}",
            tr("갈증", "T"),
            n.thirst,
            tr("피로", "F"),
            n.fatigue,
            tr("취함", "Drunk")
        );
        if text.width() <= usize::from(SIDEBAR_COLS) {
            self.paint(AMBER, text)
        } else {
            base
        }
    }

    pub(super) fn needs_summary(&self, n: &Needs) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        // A trait that moves the calorie limit shows the reserve against it.
        let kcal = if n.healthy_kcal == 17_500 {
            n.stored_kcal.to_string()
        } else {
            format!("{}/{}", n.stored_kcal, n.healthy_kcal)
        };
        format!(
            "{kcal} kcal   {} {}   {} {}",
            tr("갈증", "Thirst"),
            n.thirst,
            tr("피로", "Fatigue"),
            n.fatigue
        )
    }

    /// The bed and the chance to fall asleep, for the list of sleeps.
    pub(super) fn bed_line(&self, world: &World) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let comfort = match world.sleep_comfort() {
            Comfort::Uncomfortable => tr("불편함", "uncomfortable"),
            Comfort::Neutral => tr("보통", "neutral"),
            Comfort::Slight => tr("조금 편함", "fair"),
            Comfort::Comfortable => tr("편함", "comfortable"),
            Comfort::Very => tr("아주 편함", "very comfortable"),
        };
        let outlook = match world.sleep_outlook() {
            Outlook::Never => tr("지금은 잠들 수 없습니다", "you cannot sleep now"),
            Outlook::Later => tr(
                "조금 뒤에 다시 시도할 수 있습니다",
                "you must wait to try again",
            ),
            Outlook::Maybe => tr("뒤척일 수 있습니다", "you may toss and turn"),
            Outlook::Certain => tr("곧 잠듭니다", "you will fall asleep"),
        };
        format!("{} {comfort} · {outlook}", tr("잠자리", "Bed:"))
    }

    /// The stage of the sleep debt and what it does to the speed.
    fn debt_stage(&self, n: &Needs, world: &World) -> String {
        let tr = |ko, en| self.language.text(ko, en);
        let Some(effect) = world.deprivation() else {
            return String::new();
        };
        let stage = match n.sleep_deprivation {
            ..=4319 => tr("졸림", "drowsy"),
            4320..=5759 => tr("멍함", "foggy"),
            5760..=7199 => tr("지침", "weary"),
            7200..=8639 => tr("한계", "failing"),
            _ => tr("탈진", "collapsing"),
        };
        format!(" {stage} {} {}", tr("속도", "speed"), effect.speed)
    }

    pub(super) fn needs_inventory(&self, n: &Needs, world: &World, width: usize) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let mut condition = self.language.illness(n).to_owned();
        if n.sickness_seconds > 0 {
            condition.push_str(&format!(" {}s", n.sickness_seconds));
        }
        if n.bloated_seconds > 0 {
            condition.push_str(&format!(
                "   {} {}s",
                tr("배부름", "Full"),
                n.bloated_seconds
            ));
        }
        let color = if n.ill() { DANGER } else { MINT };
        let stage = self.debt_stage(n, world);
        let digesting = |debt: &str| {
            format!(
                "{} {} kcal   {debt} {}m{stage}",
                tr("소화 중", "Digesting"),
                n.stomach_kcal,
                n.sleep_deprivation,
            )
        };
        let mut digest = digesting(tr("수면 부족", "Sleep debt"));
        // The cost of the debt must not be cut off the narrow screen.
        if digest.width() > width {
            digest = digesting(tr("수면 부족", "Debt")).replacen("   ", "  ", 1);
        }
        let mut rows = vec![
            self.paint(WATER, line(&self.needs_summary(n))),
            line(&digest),
            line(&format!(
                "{} {:+}   {} {:+}   {} {}",
                tr("건강도", "Health"),
                n.health,
                tr("각성", "Stim"),
                n.stimulant,
                tr("속도 감소", "Speed penalty"),
                n.speed_penalty()
            )),
            self.paint(color, line(&condition)),
        ];
        if let Some(p) = n.infestation {
            let mut labels = Vec::new();
            for (present, name) in [
                (p.tapeworm, tr("촌충", "Tapeworm")),
                (p.bloodworms, tr("혈액 기생충", "Bloodworms")),
                (p.brainworms, tr("뇌 기생충", "Brainworms")),
                (p.paincysts, tr("근육 낭종", "Pain cysts")),
            ] {
                if present {
                    labels.push(name);
                }
            }
            if !labels.is_empty() {
                rows.push(self.paint(DANGER, line(&labels.join("  "))));
            }
            for (name, seconds, color) in [
                (
                    tr("메스꺼움", "Nausea"),
                    u32::from(p.nausea_seconds),
                    DANGER,
                ),
                (
                    tr("일시적 눈멂", "Blindness"),
                    u32::from(p.blind_seconds),
                    DANGER,
                ),
                (
                    tr("기침 억제", "Cough relief"),
                    p.cough_suppress_seconds,
                    MINT,
                ),
            ] {
                if seconds > 0 {
                    rows.push(self.paint(color, line(&format!("{name} {seconds}s"))));
                }
            }
        }
        if let Some(d) = n.disease {
            let mut text = String::new();
            for (label, left) in [
                (
                    tr("강한 항생제", "Strong antibiotic"),
                    d.strong_antibiotic_seconds,
                ),
                (tr("항생제", "Antibiotic"), d.antibiotic_seconds),
                (
                    tr("약한 항생제", "Weak antibiotic"),
                    d.weak_antibiotic_seconds,
                ),
                (tr("감염 회복", "Recovery"), d.recover_seconds),
            ] {
                if left == 0 {
                    continue;
                }
                let entry = format!("{label} {left}s");
                if !text.is_empty() {
                    if text.width() + 2 + entry.width() > width {
                        rows.push(self.paint(AMBER, line(&text)));
                        text.clear();
                    } else {
                        text.push_str("  ");
                    }
                }
                text.push_str(&entry);
            }
            if !text.is_empty() {
                rows.push(self.paint(AMBER, line(&text)));
            }
        }
        let active_drugs = self.active_drug_summary(world);
        if !active_drugs.is_empty() {
            let mut text = String::new();
            for entry in active_drugs {
                if !text.is_empty() {
                    if text.width() + 3 + entry.width() > width {
                        rows.push(self.paint(AMBER, line(&text)));
                        text.clear();
                    } else {
                        text.push_str(" · ");
                    }
                }
                text.push_str(&entry);
            }
            if !text.is_empty() {
                rows.push(self.paint(AMBER, line(&text)));
            }
        }
        if let Some((lit, left)) = world.smoking() {
            let name = self.language.item_name_by_id(world.map().catalog(), lit);
            rows.push(self.paint(
                AMBER,
                line(&format!(
                    "{} {name} {}",
                    tr("흡연 중", "Smoking"),
                    format_duration(self.language, left as u32)
                )),
            ));
        }
        rows
    }

    fn active_drug_summary(&self, world: &World) -> Vec<String> {
        let mut pkill_s = 0u32;
        // Every burning part has a row of its own, and one line names them.
        let mut fire_s = 0u32;
        let mut entries = Vec::new();
        for m in world.native_modifiers() {
            let secs = (m.remaining_moves / 100) as u32;
            if secs == 0 {
                continue;
            }
            if matches!(m.id, "pkill1" | "pkill2" | "pkill3" | "pkill_l") {
                pkill_s = pkill_s.max(secs);
                continue;
            }
            if m.id == "onfire" {
                fire_s = fire_s.max(secs);
                continue;
            }
            let Some(name) = effect_name(self.language, m.id) else {
                continue;
            };
            let time = format_duration(self.language, secs);
            let label = if m.id == "drunk" {
                format!(
                    "{name} {} {}",
                    self.language.text(
                        &format!("{}단계", m.intensity),
                        &format!("{},", m.intensity)
                    ),
                    time
                )
            } else {
                format!("{name} {time}")
            };
            entries.push(label);
        }
        if pkill_s > 0 {
            entries.insert(
                0,
                format!(
                    "{} {}",
                    self.language.text("진통", "Painkiller"),
                    format_duration(self.language, pkill_s)
                ),
            );
        }
        if let Some(name) = effect_name(self.language, "onfire").filter(|_| fire_s > 0) {
            let time = format_duration(self.language, fire_s);
            entries.insert(0, format!("{name} {time}"));
        }
        entries
    }

    /// The deterministic preview already accounts for raw food, parasites,
    /// stomach contents and stat caps. Random hazards are shown separately.
    pub(super) fn food_details(
        &self,
        world: &World,
        id: u64,
        food: FoodState,
        width: usize,
    ) -> Vec<String> {
        let tr = |ko, en| self.language.text(ko, en);
        let line = |s: &str| format!("  {}", fit_name(s, width));
        let n = world.needs().expect("food requires survival needs");
        let stats = food.stats;
        let cost = world.consume_cost(id);
        let medicine = world.medicine(food.kind);
        let meal = world.meal_preview(id);
        let action = if let Some(moves) = cost {
            let verb = if stats.drink {
                tr("마시기", "Drink")
            } else if medicine.is_some() || world.dose_preview(id).is_some() {
                tr("복용", "Take dose")
            } else {
                tr("먹기", "Eat")
            };
            format!("! {verb} {}s", seconds(u64::from(moves)))
        } else {
            match world.consume_preview(id) {
                Outcome::Spoiled => tr("섭취 불가", "Spoiled").into(),
                Outcome::Dirty => tr("흙투성이", "Dirty").into(),
                Outcome::MealRefused(refusal) => {
                    let (ko, en) = refusal_words(refusal);
                    tr(ko, en).into()
                }
                Outcome::DoseRefused => match world.dose_refusal(id) {
                    Some(denial) => dose_denial_words(self.language, world, food.kind, denial),
                    None => tr("섭취 불가", "Cannot consume").into(),
                },
                Outcome::TooFull => format!("{} {}s", tr("포만", "Too full"), n.bloated_seconds),
                _ => tr("섭취 불가", "Cannot consume").into(),
            }
        };
        let fresh = if food.preserved {
            format!(
                "{}  {}",
                tr("밀봉", "Sealed"),
                self.language.freshness(food)
            )
        } else {
            self.language.freshness(food)
        };
        let color = if cost.is_none() {
            DANGER
        } else if food.freshness == Freshness::GoingBad {
            AMBER
        } else {
            MINT
        };
        let mut rows = vec![self.paint(
            color,
            line(&format!("{action}   ×{}   {fresh}", food.portions)),
        )];
        let mut effects = Vec::new();
        if let Some(t) = food.temperature {
            use crt_core::FoodStorage::*;
            let mode = match t.storage {
                Ambient => tr("주변", "Ambient"),
                Fridge => tr("냉장", "Fridge"),
                Freezer => tr("냉동", "Freezer"),
                RootCellar => tr("저장고", "Cellar"),
                Heater => tr("난방", "Heater"),
            };
            effects.push(format!("{mode} {}°C", t.temperature_c));
        }
        if let Some(next) = world.after_consuming(id) {
            if let Some(medicine) = medicine {
                effects.push(
                    match medicine {
                        Medicine::StrongAntibiotic => {
                            tr("항생제 +12시간 · 역행", "Antibiotic +12h · reverse")
                        }
                        Medicine::Antibiotic => {
                            tr("항생제 +12시간 · 정지", "Antibiotic +12h · pause")
                        }
                        Medicine::WeakAntibiotic => {
                            tr("항생제 +12시간 · ¼속도", "Antibiotic +12h · ¼ speed")
                        }
                        Medicine::Antiparasitic
                            if n.treatment_pain_rolls() > 0 && !world.has_mutation("NOPAIN") =>
                        {
                            if n.treatment_pain_rolls() == 2 {
                                tr("기생충 제거 · 고통 +16~48", "Cure parasites · pain +16–48")
                            } else {
                                tr("기생충 제거 · 고통 +8~24", "Cure parasites · pain +8–24")
                            }
                        }
                        Medicine::Antiparasitic if n.parasites => {
                            tr("기생충 제거", "Cure parasites")
                        }
                        Medicine::Antiparasitic => tr("기생충 없음", "No parasites"),
                    }
                    .to_owned(),
                );
            }
            if medicine.is_none() || next.stomach_kcal != n.stomach_kcal {
                effects.push(format!("{:+} kcal", next.stomach_kcal - n.stomach_kcal));
            }
            if let Some(taste) = world.fungicide_taste_preview(id) {
                if taste.power_spent_j > 0 {
                    effects.push(format!(
                        "{} -{} J",
                        tr("미각 장치", "Taste CBM"),
                        taste.power_spent_j
                    ));
                }
                effects.push(format!("{} → {:+}", tr("의욕", "Morale"), taste.morale));
            }
            if let Some(meal) = &meal {
                if let Some((after, before)) = meal
                    .morale
                    .zip(world.training().map(|t| t.effective_morale()))
                {
                    if after != before || meal.eaten > 0 {
                        effects.push(format!("{} {before:+}→{after:+}", tr("의욕", "Morale")));
                    }
                }
                if meal.power_spent_j > 0 {
                    effects.push(format!(
                        "{} -{} J",
                        tr("미각 장치", "Taste CBM"),
                        meal.power_spent_j
                    ));
                } else if meal.boring {
                    effects.push(tr("질려서 맛 없음", "Too boring to enjoy").into());
                } else if meal.eaten > 0 {
                    let times = meal.eaten;
                    effects.push(format!(
                        "{}{times}{}",
                        tr("2일간 ", "eaten "),
                        tr("번 먹음", "x in 2 days")
                    ));
                }
            }
            for (label, before, after) in [
                (tr("갈증", "Thirst"), n.thirst, next.thirst),
                (tr("피로", "Fatigue"), n.fatigue, next.fatigue),
                (tr("건강도", "Health"), n.health, next.health),
                (tr("각성", "Stim"), n.stimulant, next.stimulant),
            ] {
                if after != before {
                    effects.push(format!(
                        "{label} {:+}",
                        i64::from(after) - i64::from(before)
                    ));
                }
            }
            if next.bloated_seconds > n.bloated_seconds {
                effects.push(format!(
                    "{} {}s",
                    tr("배부름", "Full"),
                    next.bloated_seconds
                ));
            }
        } else {
            effects.push(format!(
                "{} {} kcal  {} {:+}",
                tr("1회", "Per serving"),
                stats.effective_kcal(),
                tr("수분", "Quench"),
                stats.quench
            ));
        }
        let mut warnings = Vec::new();
        if let Some(meal) = &meal {
            // Nearly every meal of a full survivor wastes something. Only
            // the question says so, and the effects keep their room.
            for (ko, en) in meal.warnings.iter().filter_map(|&w| warning_label(w)) {
                warnings.push(tr(ko, en).into());
            }
            if meal.health < 0 {
                warnings.push(format!(
                    "{} {}",
                    tr("건강 추세", "Health trend"),
                    meal.health
                ));
            }
            if let Some([short, long]) = meal.poison_seconds {
                warnings.push(format!(
                    "{} {}~{}{}",
                    tr("식중독", "Poisoning"),
                    short / 60,
                    long / 60,
                    tr("분", " min")
                ));
            }
        }
        if stats.effective_kcal() > 0 && n.infestation.is_some_and(|i| i.nausea_seconds > 0) {
            warnings.push(tr("메스꺼움 · 구토 위험", "Nausea · vomiting risk").into());
        }
        if stats.unsafe_to_eat {
            warnings.push(tr("위험", "Unsafe").into());
        }
        if world.water_sources_enabled() && world.item_id(food.kind) == "water" {
            if let Some(plan) = world.water_purification(id) {
                warnings.push(format!(
                    "Y {} #{} ×{} {}s",
                    tr("정수", "purify"),
                    plan.tool,
                    plan.charges,
                    seconds(u64::from(plan.moves))
                ));
            } else {
                warnings.push(tr("끓이거나 정수 도구 필요", "Boil or use a purifier").into());
            }
        }
        if stats.raw {
            warnings.push(tr("날것", "Raw").into());
        }
        if stats.parasites > 0 {
            warnings.push(format!(
                "{} 1/{}",
                tr("기생충", "Parasites"),
                stats.parasites
            ));
        }
        if stats.contamination > 0 {
            warnings.push(format!(
                "{} {}%",
                tr("오염", "Contamination"),
                stats.contamination
            ));
        }
        if let Some(dose) = world.dose_preview(id) {
            let (dose_effects, dose_warnings) = dose_preview_parts(self.language, &dose);
            for part in dose_effects {
                if !effects.contains(&part) {
                    effects.push(part);
                }
            }
            for warn in dose_warnings {
                if !warnings.contains(&warn) {
                    warnings.push(warn);
                }
            }
        }
        let mut text = effects.join("  ");
        if text.width() > width && warnings.is_empty() {
            let mut extra = Vec::new();
            while text.width() > width && effects.len() > 1 {
                extra.push(effects.pop().expect("remaining effect"));
                text = effects.join("  ");
            }
            extra.reverse();
            rows.push(self.paint(WATER, line(&text)));
            rows.push(self.paint(DIM, line(&extra.join("  "))));
        } else {
            rows.push(self.paint(WATER, line(&text)));
            if !warnings.is_empty() {
                rows.push(self.paint(DANGER, line(&warnings.join("  "))));
            }
        }
        rows
    }
}

/// The question before a meal says each warning in full.
pub(super) fn warning_words(warning: MealWarning) -> (&'static str, &'static str) {
    match warning {
        MealWarning::Rotten => (
            "이건 푹 썩은데다 냄새도 지독합니다!",
            "This is rotten and smells awful!",
        ),
        MealWarning::HumanFlesh => (
            "인육을 먹는다는 생각만으로도 구역질이 납니다.",
            "The thought of eating human flesh makes you feel sick.",
        ),
        MealWarning::Allergy => (
            "속이 안 좋아질 것입니다. (알러지)",
            "Your stomach won't be happy (allergy).",
        ),
        MealWarning::NotRotten => (
            "속이 안 좋아질 것입니다. (음식이 덜 썩음)",
            "Your stomach won't be happy (not rotten enough).",
        ),
        MealWarning::Full => (
            "이미 배가 불러서 남는 양은 버려집니다.",
            "You are full. The excess will be wasted.",
        ),
        MealWarning::Poisonous => ("독이 있어 보입니다.", "It looks poisonous."),
        MealWarning::Unhealthy => ("몸에 나빠 보입니다.", "This looks unhealthy."),
        MealWarning::Unclean => ("깨끗해 보이지 않습니다.", "This looks unclean."),
        MealWarning::Plantable => (
            "흙더미에 심을 수도 있습니다.",
            "You could plant it in a mound of dirt.",
        ),
    }
}

/// The same warnings in the narrow detail rows of a list.
fn warning_label(warning: MealWarning) -> Option<(&'static str, &'static str)> {
    match warning {
        MealWarning::Rotten => Some(("썩음", "Rotten")),
        MealWarning::HumanFlesh => Some(("인육", "Human flesh")),
        MealWarning::Allergy => Some(("알레르기", "Allergy")),
        MealWarning::NotRotten => Some(("덜 썩음", "Not rotten enough")),
        MealWarning::Poisonous => Some(("독", "Poisonous")),
        // The line of the item already calls it unsafe.
        MealWarning::Unhealthy
        | MealWarning::Unclean
        | MealWarning::Plantable
        | MealWarning::Full => None,
    }
}

/// Why the survivor cannot eat this at all.
pub(super) fn refusal_words(refusal: MealRefusal) -> (&'static str, &'static str) {
    match refusal {
        MealRefusal::MarlossAvoided => (
            "그 일을 겪고도요? 저 외계의 독은 먹지 않습니다.",
            "After last time? You're not eating that alien poison.",
        ),
        MealRefusal::MarlossUnneeded => (
            "우리에게 이 발판은 더 필요 없다.",
            "We no longer require this scaffolding.",
        ),
        MealRefusal::NotFood => (
            "먹을 수 있는 음식이 아닙니다.",
            "That does not look edible to you.",
        ),
        MealRefusal::UnderWater => (
            "물속에서는 먹을 수 없습니다.",
            "You cannot eat under water.",
        ),
        MealRefusal::WrongForm => (
            "그대로는 먹을 수 없습니다.",
            "Not edible in its current form.",
        ),
        MealRefusal::Mycus => (
            "우리에게 맞지 않는 음식입니다.",
            "We cannot eat that. It is not right for us.",
        ),
        MealRefusal::Proboscis => (
            "대롱 입으로는 마실 것만 먹을 수 있습니다.",
            "You can only drink with a proboscis.",
        ),
        MealRefusal::Carnivore => ("식물성 음식은 먹을 수 없습니다.", "You cannot eat plants."),
        MealRefusal::Herbivore => (
            "고기와 알은 먹을 수 없습니다.",
            "You cannot eat meat or eggs.",
        ),
        MealRefusal::OnlySome => (
            "몸이 받아들이지 않는 음식입니다.",
            "Your body cannot take this food.",
        ),
    }
}

pub(super) fn format_duration(language: Language, secs: u32) -> String {
    if secs >= 3600 {
        let h = secs / 3600;
        let m = secs / 60 % 60;
        if m > 0 {
            language
                .text(&format!("{h}시간 {m}분"), &format!("{h}h {m}m"))
                .into()
        } else {
            language.text(&format!("{h}시간"), &format!("{h}h")).into()
        }
    } else if secs >= 60 {
        let m = secs / 60;
        language.text(&format!("{m}분"), &format!("{m}m")).into()
    } else {
        language
            .text(&format!("{secs}초"), &format!("{secs}s"))
            .into()
    }
}

pub(super) fn effect_name(language: Language, id: &str) -> Option<&'static str> {
    let (ko, en) = match id {
        "pkill1" | "pkill2" | "pkill3" | "pkill_l" => ("진통", "Painkiller"),
        "drunk" => ("취함", "Drunk"),
        "cig" => ("니코틴", "Nicotine"),
        "cocaine_high" => ("코카인", "Cocaine high"),
        "weed_high" => ("대마", "Weed high"),
        "meth" => ("각성제(메스)", "Meth"),
        "took_xanax" => ("자낙스", "Xanax"),
        "took_prozac" => ("프로작", "Prozac"),
        "took_prozac_bad" => ("프로작 부작용", "Prozac adverse"),
        "valium" => ("항경련제", "Anticonvulsant"),
        "took_thorazine" => ("토라진", "Thorazine"),
        "adrenaline" => ("아드레날린 분비", "Adrenaline Rush"),
        "jetinjector" => ("RX12 회복 효과", "RX12 Healing Rush"),
        "took_flumed" => ("감기약", "Cold medicine"),
        "took_antiasthmatic" => ("천식약", "Antiasthmatic"),
        "took_antinarcoleptic" => ("GHB", "GHB"),
        "melatonin" => ("멜라토닌", "Melatonin"),
        "fungal_rage" => ("진균 광분", "Fungal rage"),
        "iodine" => ("아이오딘", "Iodine"),
        "lactaid" => ("유당 소화제", "Lactaid"),
        "hallu" => ("환각", "Hallucinating"),
        "pblue" => ("프러시안 블루", "Prussian blue"),
        "tummy_tablet" => ("진정된 위장", "Soothed stomach"),
        "cureall" | "cureall_lesser" => ("해독", "Cure-all"),
        "panacea" => ("만병통치약", "Panacea"),
        "stimpack" => ("각성제 투여", "Stimpack"),
        "potion_numbness" => ("마비 물약", "Numbness"),
        "potion_strength" => ("힘 물약", "Strength"),
        "potion_speed" => ("속도 물약", "Speed"),
        "cough_suppress" => ("기침 억제", "Cough relief"),
        "shakes" => ("떨림", "Shakes"),
        "visuals" => ("시각 왜곡", "Visuals"),
        "nausea" => ("메스꺼움", "Nausea"),
        "sleep" => ("수면", "Sleep"),
        "onfire" => ("불붙음", "On fire"),
        _ => return None,
    };
    Some(
        language
            .lookup_inline(en, None, None)
            .unwrap_or_else(|| language.text(ko, en)),
    )
}

pub(super) fn dose_preview_parts(
    language: Language,
    dose: &DosePreview,
) -> (Vec<String>, Vec<String>) {
    let tr = |ko, en| language.text(ko, en);
    let mut effects = Vec::new();
    let mut warnings = Vec::new();
    let mut pkill_s = 0u32;
    for (id, secs) in &dose.effects {
        if matches!(id.as_str(), "pkill1" | "pkill2" | "pkill3" | "pkill_l") {
            pkill_s = pkill_s.max(*secs);
            continue;
        }
        if let Some(name) = effect_name(language, id) {
            if *secs > 0 {
                effects.push(format!("{name} {}", format_duration(language, *secs)));
            } else {
                effects.push(name.to_owned());
            }
        }
    }
    if pkill_s > 0 {
        effects.insert(
            0,
            format!(
                "{} {}",
                tr("진통", "Painkiller"),
                format_duration(language, pkill_s)
            ),
        );
    }
    let delta = dose.stimulant[1] - dose.stimulant[0];
    if delta != 0 {
        effects.push(format!("{} {delta:+}", tr("각성", "Stim")));
    }
    if let Some([_, next_level]) = dose.drunk {
        if dose.drunk_seconds > 0 {
            let dur = format_duration(language, dose.drunk_seconds as u32);
            effects.push(format!(
                "{} {dur} ({})",
                tr("취함", "Drunk"),
                language.text(&format!("{next_level}단계"), &format!("level {next_level}"))
            ));
        }
        if next_level >= 5 {
            warnings.push(tr("치명적", "deadly").into());
        } else if next_level == 4 {
            warnings.push(tr("기절할 수 있음", "may pass out").into());
        }
    }
    if dose.overdose_risk {
        warnings.push(tr("과다 복용 위험", "overdose risk").into());
    }
    (effects, warnings)
}

pub(super) fn dose_denial_words(
    language: Language,
    world: &World,
    item: Item,
    denial: DoseDenial,
) -> String {
    let item_name = language.item_name_of(world, item);
    match denial {
        DoseDenial::Tool(tool) | DoseDenial::Charges(tool) => {
            let tool_name = language.item_name_of(world, tool);
            language
                .text(
                    &format!("{item_name}: {tool_name}이(가) 필요합니다."),
                    &format!("You need {tool_name} to consume {item_name}!"),
                )
                .into()
        }
        DoseDenial::Apparatus => language
            .text("피울 도구가 필요합니다.", "You need a smoking apparatus.")
            .into(),
        DoseDenial::NoFire => language
            .text("불씨가 필요합니다!", "You need a source of fire!")
            .into(),
        DoseDenial::Smoking => language
            .text("이미 피우고 있습니다.", "You're already smoking.")
            .into(),
    }
}

pub(super) fn dose_note_words(language: Language, world: &World, note: DoseNote) -> String {
    let tr = |ko, en| language.text(ko, en);
    match note {
        DoseNote::Marloss(note) => tr(note.words().0, note.words().1).into(),
        DoseNote::Vitamin(note) => tr(note.words().0, note.words().1).into(),
        DoseNote::Use(note) => {
            let name = |lang: Language| {
                note.item()
                    .map_or("", |item| lang.item_name_of(world, item))
            };
            if let Some(line) = world.speech_line(note) {
                let said = language.lookup_inline(line, None, None).unwrap_or(line);
                return language
                    .text(
                        &format!("\"{said}\"(이)라는 소리가 들립니다."),
                        &format!("You hear \"{said}\""),
                    )
                    .into();
            }
            let (ko, en) = note.words(name(language), name(language));
            language.text(&ko, &en).into()
        }
        DoseNote::Artifact(note) => super::artifacts::note_words(language, world, note),
        DoseNote::TooMuch => tr(
            "니코틴이 과해 속이 메스껍습니다.",
            "Ugh, too much nicotine… you feel nasty.",
        )
        .into(),
        DoseNote::Hollow => tr(
            "느닷없이 몸 안이 텅 빈 느낌이 듭니다.",
            "You suddenly feel hollow inside.",
        )
        .into(),
        DoseNote::Shakes => tr("떨림이 멈추지 않습니다.", "You shake uncontrollably.").into(),
        DoseNote::Nausea => tr("구역질이 납니다...", "You feel nauseous…").into(),
        DoseNote::Spasm => tr(
            "근육이 경련해 쓰러집니다!",
            "Your muscles spasm! You fall to the ground!",
        )
        .into(),
        DoseNote::Blackout => tr("의식을 잃었습니다!", "You black out!").into(),
        DoseNote::Tired => tr("피곤합니다...", "You feel tired…").into(),
        DoseNote::Sleepy => tr("졸립니다...", "You feel sleepy…").into(),
        DoseNote::Dread => tr(
            "느낌이 영 좋지 않습니다.",
            "You have a bad feeling about this.",
        )
        .into(),
        DoseNote::Inhaler => tr(
            "호흡기로 숨을 들이마십니다.",
            "You take a puff from your inhaler.",
        )
        .into(),
        DoseNote::CuffsShock => tr(
            "악! 수갑이 전기충격을 가합니다!",
            "Ouch, the cuffs shock you!",
        )
        .into(),
        DoseNote::CuffsGrounded => tr(
            "수갑이 전기를 주려 하지만 막혔습니다.",
            "The cuffs try to shock you, but you're protected.",
        )
        .into(),
        DoseNote::CuffsSpark => tr(
            "전자 수갑에서 불꽃이 튑니다!",
            "The electronic handcuffs spark with electricity!",
        )
        .into(),
        DoseNote::CuffsOpened => tr(
            "손의 전자 수갑이 열렸습니다!",
            "The electronic handcuffs on your hands opened!",
        )
        .into(),
        DoseNote::CuffsSwitchedOff => tr(
            "전자 수갑이 저절로 꺼졌습니다!",
            "The electronic handcuffs automatically turned off!",
        )
        .into(),
        DoseNote::CuffsBionic => tr(
            "생체 전기가 흘러 수갑이 풀립니다!",
            "Your bionic shocks the cuffs, and they come off!",
        )
        .into(),
        DoseNote::CuffsPulsed => tr(
            "수갑이 불꽃을 튀기고 손을 풀어 줍니다!",
            "The cuffs spark briefly, then release your hands!",
        )
        .into(),
        DoseNote::CuffsDrained => tr(
            "방전이 전자 수갑에도 흐른 듯합니다.",
            "The cuffs seem to be affected by the discharge.",
        )
        .into(),
        DoseNote::CuffsClamped => tr(
            "수갑이 손목을 꽉 조여 벗을 수 없습니다.",
            "The cuffs are clamped tightly. You can't take them off.",
        )
        .into(),
        DoseNote::CuffsDischarged => tr(
            "방전된 수갑은 벗을 수 있습니다.",
            "The cuffs have discharged and can be taken off.",
        )
        .into(),
        DoseNote::RadioCarBlocked => tr(
            "장애물에 부딪히는 소리가 납니다.",
            "Sound of a collision with an obstacle.",
        )
        .into(),
        DoseNote::RadioCarGone => tr("연결된 RC카 없음.", "No radio car connected.").into(),
        DoseNote::FinishedSmoke(kind) => {
            let name = language.item_name_of(world, kind);
            language
                .text(
                    &format!("{name}: 다 피웠습니다."),
                    &format!("You finish your {name}."),
                )
                .into()
        }
    }
}
