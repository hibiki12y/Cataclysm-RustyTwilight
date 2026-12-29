//! A paid scan opens a read-only result list. Reopening or scrolling it is free.
use crate::{
    controls::{
        panels::{Deed, PanelDef, Step},
        PanelMenu, Session,
    },
    view::{
        marks::Tone,
        panels::{ListPanel, PanelRow},
        Language,
    },
};

pub(super) const RESULT: u32 = 6;

pub(in crate::controls) const PANEL: PanelDef = PanelDef {
    id: "blood-analysis",
    key: None,
    label: ("혈액 검사 결과", "Blood Test Results"),
    available: |game| {
        let mission = &game.mission;
        !mission.phase.finished()
            && (mission.world.autodoc_patient()
                || mission.world.has_blood_analyzer()
                    && mission
                        .campaign
                        .as_ref()
                        .and_then(|c| c.powers_report.as_ref())
                        .is_some_and(|r| r.blood_analysis()))
    },
    open: |_| Step::Free,
    content: list,
    choose: |_, _, deed| {
        if matches!(deed, Deed::Act('.')) {
            Ok(Step::Close)
        } else {
            anyhow::bail!("no such action")
        }
    },
};

fn list(game: &Session, _: &PanelMenu, lang: Language) -> ListPanel {
    let mut list = ListPanel::new(PANEL.id, lang.text(PANEL.label.0, PANEL.label.1));
    let results = game.mission.world.blood_analysis_results();
    for (i, (description, good)) in results.into_iter().enumerate() {
        let label = lang.translate_inline_owned(description, None, None, korean(description));
        let (symbol, tone) = if good {
            ("+", Tone::Good)
        } else {
            ("!", Tone::Danger)
        };
        list.rows.push(PanelRow {
            tone: Some(tone),
            ..PanelRow::new(i as u64 + 1, [symbol, &label])
        });
    }
    if list.rows.is_empty() {
        list.rows.push(PanelRow::new(
            1,
            [lang.text("검출된 효과 없음", "No effects.")],
        ));
    }
    list.action('.', lang.text("닫기", "Close"));
    list
}

fn korean(description: &str) -> Option<&'static str> {
    Some(match description {
        "Adrenaline Spike" => "아드레날린 급증",
        "Alcohol" => "알코올",
        "Anemia" => "빈혈",
        "Antiasthmatics" => "천식 치료제",
        "Antibiotics" => "항생제",
        "Anticholinergic Tropane Alkaloids" => "항콜린성 트로판 알칼로이드",
        "Antipsychotics" => "항정신병약",
        "Antitoxin" => "항독소",
        "Bacterial Infection" => "세균 감염",
        "Benzodiazepines" => "벤조디아제핀",
        "Cytotoxic Venom" => "세포독",
        "Depressants" => "중추신경 억제제",
        "Fungal Infection" => "곰팡이 감염",
        "Fungal Rage" => "곰팡이의 분노",
        "GHB" => "GHB",
        "Hallucinations" => "환각",
        "Healing Medication" => "치유 약물",
        "Heavy Painkiller" => "강한 진통제",
        "Hemolytic Parasites" => "용혈성 기생충",
        "Hypervitaminosis" => "비타민 과다증",
        "Hypocalcemia" => "저칼슘혈증",
        "Insect Parasite" => "기생 곤충",
        "Intestinal Parasite" => "장내 기생충",
        "Intoxicant: Other" => "기타 취기 유발 물질",
        "Intoxicant: THC" => "취기 유발 물질 THC",
        "Intracranial Parasites" => "두개내 기생충",
        "Intramuscular Parasites" => "근육 내 기생충",
        "Irradiated" => "방사선 피폭",
        "Lactase Supplement" => "유당 분해 효소 보충제",
        "Melatonin" => "멜라토닌",
        "Methamphetamines" => "메스암페타민",
        "Minor Painkiller" => "약한 진통제",
        "Moderate Painkiller" => "중간 강도 진통제",
        "Narcosis" => "마취",
        "Neurotoxic Poison" => "신경독",
        "Nicotine" => "니코틴",
        "Painkiller" => "진통제",
        "Paralyzing Poison" => "마비독",
        "Poison" => "독",
        "Potassium Iodide" => "요오드화 칼륨",
        "Prozac" => "프로작",
        "Prussian Blue" => "프러시안 블루",
        "Scurvy" => "괴혈병",
        "Slow-Release Painkiller" => "서방형 진통제",
        "Stimulants" => "각성제",
        "Stung" => "독침에 쏘임",
        "Unknown Fungal Stimulants" => "미확인 곰팡이 각성제",
        "Unknown Organic Toxin" => "미확인 유기 독소",
        "Vitamin A Deficiency" => "비타민 A 결핍",
        "Vitamin B Deficiency" => "비타민 B 결핍",
        "Xanax" => "자낙스",
        _ => return None,
    })
}
