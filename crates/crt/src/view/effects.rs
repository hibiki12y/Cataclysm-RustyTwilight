//! The names of the timed effects and of the body parts that carry them. A
//! save and the history keep BN's ids, but the player reads these words.
use super::Language;

/// An effect id with its name at each level, Korean and English. The English
/// names are those of BN. A higher level than the last one keeps its name.
type Names = (&'static str, &'static [(&'static str, &'static str)]);

const PAINKILLERS: &[(&str, &str)] = &[("진통제", "Painkillers")];

const NAMES: &[Names] = &[
    ("adrenaline", &[("아드레날린 분비", "Adrenaline Rush")]),
    (
        "adrenaline_comedown",
        &[("아드레날린 후유증", "Adrenaline Comedown")],
    ),
    (
        "adrenaline_mycus",
        &[
            ("균류의 유예", "Mycus Respite"),
            ("균류의 분노", "Mycus Wrath"),
        ],
    ),
    (
        "anemia",
        &[
            ("철분 결핍", "Iron deficiency"),
            ("초기 빈혈", "Early anemia"),
            ("빈혈", "Anemia"),
        ],
    ),
    ("antitoxin", &[("해독제", "Antitoxin")]),
    ("assisted", &[("보조 받음", "Assisted")]),
    (
        "asthma",
        &[
            ("천식", "Asthma"),
            ("천식", "Asthma"),
            ("천식", "Asthma"),
            ("천식", "Asthma"),
            ("심한 천식", "Heavy Asthma"),
        ],
    ),
    ("attention", &[("주시당함", "Being Watched")]),
    ("badpoison", &[("심한 중독", "Badly Poisoned")]),
    ("blind", &[("실명", "Blind")]),
    ("blisters", &[("물집", "Blisters")]),
    ("cig", &[("니코틴", "Nicotine")]),
    ("cocaine_high", &[("코카인 도취", "High")]),
    ("command_buff", &[("고양", "Empowered")]),
    ("contacts", &[("콘택트렌즈", "Contact Lenses")]),
    ("corroding", &[("부식", "Corroding")]),
    ("datura", &[("다투라 중독", "Experiencing Datura")]),
    ("dazed", &[("멍함", "Dazed")]),
    (
        "deaf",
        &[
            ("청력 저하", "Impaired hearing"),
            ("이명", "Ringing ears"),
            ("청력 상실", "Deaf"),
        ],
    ),
    ("downed", &[("쓰러짐", "Downed")]),
    (
        "drunk",
        &[
            ("알딸딸함", "Tipsy"),
            ("취함", "Drunk"),
            ("만취", "Trashed"),
            ("인사불성", "Wasted"),
            ("곤드레만드레", "Dead Drunk"),
        ],
    ),
    ("fearparalyze", &[("공포에 질림", "Feared")]),
    ("feral_killed_recently", &[("맑은 정신", "Lucidity")]),
    ("fetid_goop", &[("악취 점액 범벅", "Covered in fetid goop")]),
    (
        "formication",
        &[
            ("가려운 피부", "Itchy skin"),
            ("꿈틀거리는 피부", "Writhing skin"),
            ("피부 속 벌레", "Bugs in skin"),
        ],
    ),
    ("glare", &[("눈부심", "Glare")]),
    ("got_checked", &[("검진 받음", "Got a check-up")]),
    ("grabbed", &[("붙잡힘", "Grabbed")]),
    ("hypervitaminosis", &[("비타민 과다증", "Hypervitaminosis")]),
    (
        "hypocalcemia",
        &[
            ("저칼슘혈증", "Hypocalcemia"),
            ("약한 뼈", "Weak bones"),
            ("부서지기 쉬운 뼈", "Brittle bones"),
        ],
    ),
    (
        "hypovitA",
        &[
            ("비타민 A 결핍", "VitA deficiency"),
            ("시력 저하", "Poor vision"),
            ("야맹증", "Night blindness"),
        ],
    ),
    (
        "hypovitB",
        &[
            ("비타민 B12 결핍", "B12 deficiency"),
            ("더딘 회복", "Slow healing"),
            ("회복 불능", "No healing"),
        ],
    ),
    ("iodine", &[("요오드화칼륨 복용", "Took potassium iodide")]),
    (
        "jetinjector",
        &[
            ("RX12 치료 후유증", "RX12 Healing Comedown"),
            ("RX12 치료 효과", "RX12 Healing Rush"),
        ],
    ),
    ("lack_sleep", &[("수면 부족", "Lacking Sleep")]),
    ("lactaid", &[("락타아제 보충제", "Lactase Supplement")]),
    ("melatonin", &[("멜라토닌 보충제", "Melatonin Supplements")]),
    ("meth", &[("필로폰 도취", "High on Meth")]),
    (
        "migo_atmosphere",
        &[
            ("악취 나는 공기", "Stinking air"),
            ("어지러운 공기", "Disorienting air"),
            ("어지러운 공기", "Disorienting air"),
            ("숨 막히는 공기", "Smothering air"),
        ],
    ),
    ("motor_seizure", &[("발작", "Seizure")]),
    (
        "mutating",
        &[
            ("근질거리는 피부", "Crawling skin"),
            ("꿈틀거리는 살결", "Crawling flesh"),
            ("뒤틀리는 육신", "Twisting flesh"),
        ],
    ),
    ("nausea", &[("메스꺼움", "Nausea")]),
    ("onfire", &[("불붙음", "On Fire")]),
    ("panacea", &[("만병통치약", "Panacea")]),
    (
        "paralyzepoison",
        &[
            ("둔해짐", "Slowed"),
            ("둔해짐", "Slowed"),
            ("둔해짐", "Slowed"),
            ("둔해짐", "Slowed"),
            ("둔해짐", "Slowed"),
            ("굼뜸", "Sluggish"),
            ("굼뜸", "Sluggish"),
            ("굼뜸", "Sluggish"),
            ("굼뜸", "Sluggish"),
            ("굼뜸", "Sluggish"),
            ("부분 마비", "Partially Paralyzed"),
            ("부분 마비", "Partially Paralyzed"),
            ("부분 마비", "Partially Paralyzed"),
            ("부분 마비", "Partially Paralyzed"),
            ("부분 마비", "Partially Paralyzed"),
            ("완전 마비", "Totally Paralyzed"),
        ],
    ),
    ("pblue", &[("프러시안 블루 복용", "Took Prussian blue")]),
    ("pkill", PAINKILLERS),
    ("pkill1", PAINKILLERS),
    ("pkill2", PAINKILLERS),
    ("pkill3", PAINKILLERS),
    ("pkill_l", PAINKILLERS),
    ("poison", &[("중독", "Poisoned")]),
    ("rat", &[("쥐 변이 징후", "Ratting")]),
    ("relax_gas", &[("이완 가스", "Relaxation gas")]),
    ("sap", &[("수액에 덮임", "Sap-coated")]),
    (
        "scurvy",
        &[
            ("초기 괴혈병", "Early scurvy"),
            ("괴혈병", "Scurvy"),
            ("심한 괴혈병", "Bad Scurvy"),
        ],
    ),
    ("shakes", &[("떨림", "Shakes")]),
    ("slimed", &[("점액 범벅", "Slimed")]),
    ("smoke", &[("연기", "Smoke")]),
    ("snow_glare", &[("설원 눈부심", "Snow glare")]),
    (
        "spores",
        &[
            ("포자 묻음", "Spore dusted"),
            ("포자 덮임", "Spore covered"),
            ("포자 범벅", "Spore coated"),
        ],
    ),
    (
        "stimpack",
        &[
            ("RX11 각성제 후유증", "RX11 Stimulant Comedown"),
            ("RX11 각성 효과", "RX11 Stimulant Rush"),
        ],
    ),
    ("stung", &[("벌에 쏘임", "Stung")]),
    ("supercharged", &[("과충전", "Supercharged")]),
    ("teargas", &[("최루 가스", "Tear gas")]),
    ("teleglow", &[("차원 왜곡 후유증", "Dimensional Stress")]),
    (
        "took_antiasthmatic",
        &[("천식약 복용", "Took antiasthmatic drugs")],
    ),
    ("took_antinarcoleptic", &[("기면증약 복용", "Took GHB")]),
    ("took_prozac", &[("프로작 복용", "Took Prozac")]),
    (
        "took_prozac_bad",
        &[("프로작 부작용", "Prozac adverse reaction")],
    ),
    ("took_xanax", &[("자낙스 복용", "Took Xanax")]),
    (
        "toxin_buildup",
        &[
            ("", ""),
            ("이상한 느낌", "Weird feeling"),
            ("딴 세상 같은 느낌", "Otherworldly feeling"),
            ("연쇄 변이", "Mutagenic cascade"),
        ],
    ),
    ("tpollen", &[("꽃가루 흡입", "Pollen Inhalation")]),
    ("tummy_tablet", &[("속이 진정됨", "Soothed stomach")]),
    ("took_thorazine", &[("소라진 복용", "Took Thorazine")]),
    ("valium", &[("항경련제 복용", "Took anticonvulsant drugs")]),
    ("venom_dmg", &[("독에 부은 상처", "Poisoned Wound")]),
    ("venom_weaken", &[("쇠약 독", "Weakening Poison")]),
    ("visuals", &[("환각", "Hallucinating")]),
    ("weed_high", &[("대마 도취", "High")]),
    ("zapped", &[("감전", "Zapped")]),
    ("dazed_emote", &[("멍함 (감정 표현)", "Dazed (emote)")]),
    ("high_emote", &[("도취 (감정 표현)", "High (emote)")]),
    ("drunk_emote", &[("취함 (감정 표현)", "Drunk (emote)")]),
    (
        "evil_emote",
        &[("사악한 기운 (감정 표현)", "Evil Aura (emote)")],
    ),
    (
        "heart_emote",
        &[("사랑에 빠짐 (감정 표현)", "In Love (emote)")],
    ),
    (
        "nausea_emote",
        &[("메스꺼움 (감정 표현)", "Nausea (emote)")],
    ),
    (
        "shrieking_emote",
        &[("비명 (감정 표현)", "Shrieking (emote)")],
    ),
    ("winded_emote", &[("숨참 (감정 표현)", "Winded (emote)")]),
    ("tired_emote", &[("피곤함 (감정 표현)", "Tired (emote)")]),
    ("bleed_emote", &[("출혈 (감정 표현)", "Bleeding (emote)")]),
    (
        "downed_emote",
        &[("누워 있음 (감정 표현)", "Laying Down (emote)")],
    ),
    ("poison_emote", &[("중독 (감정 표현)", "Poison (emote)")]),
    (
        "bouldering_emote",
        &[("바위 오르기 (감정 표현)", "Bouldering (emote)")],
    ),
    ("hot_emote", &[("더움 (감정 표현)", "Hot (emote)")]),
    ("cold_emote", &[("추움 (감정 표현)", "Cold (emote)")]),
    (
        "glowing_emote",
        &[("빛나는 기운 (감정 표현)", "Glowing Aura (emote)")],
    ),
    (
        "blue_aura_emote",
        &[("푸른 기운 (감정 표현)", "Blue Aura (emote)")],
    ),
    ("glare_emote", &[("아름다움 (감정 표현)", "Beauty (emote)")]),
    (
        "teargas_emote",
        &[("최루가스 (감정 표현)", "Teargas (emote)")],
    ),
    (
        "playing_instrument_emote",
        &[("악기 연주 (감정 표현)", "Musical (emote)")],
    ),
    (
        "visuals_emote",
        &[("안절부절못함 (감정 표현)", "Tweaking (emote)")],
    ),
];

/// The name of an effect at this level. Checks loaded translation files first,
/// then the built-in Korean/English table. An unknown effect keeps its id.
pub(super) fn name(language: Language, id: &str, level: u16) -> &str {
    let Some((_, levels)) = NAMES.iter().find(|(known, _)| *known == id) else {
        return id;
    };
    let at = usize::from(level.max(1) - 1).min(levels.len() - 1);
    let (ko, en) = levels[at];
    if !en.is_empty() {
        let context = (id == "smoke").then_some("inhaled");
        if let Some(found) = language.lookup_inline(en, context, None) {
            return found;
        }
    }
    language.text(ko, en)
}

impl Language {
    /// The chat menu omits the suffix shown on the active status effect.
    pub(crate) fn emote_name(self, id: &str) -> &str {
        let label = name(self, id, 1);
        label
            .strip_suffix(" (emote)")
            .or_else(|| label.strip_suffix(" (감정 표현)"))
            .unwrap_or(label)
    }
}

/// The name of one of BN's body parts.
pub(super) fn part(language: Language, id: &str) -> &str {
    let (ko, en) = match id {
        "torso" => ("몸통", "Torso"),
        "head" => ("머리", "Head"),
        "eyes" => ("눈", "Eyes"),
        "mouth" => ("입", "Mouth"),
        "arm_l" => ("왼팔", "L arm"),
        "arm_r" => ("오른팔", "R arm"),
        "hand_l" => ("왼손", "L hand"),
        "hand_r" => ("오른손", "R hand"),
        "leg_l" => ("왼다리", "L leg"),
        "leg_r" => ("오른다리", "R leg"),
        "foot_l" => ("왼발", "L foot"),
        "foot_r" => ("오른발", "R foot"),
        other => return other,
    };
    language.text(ko, en)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::path::Path;

    /// Every effect that a save can bring needs words for the screen. Read
    /// BN's own effect file and compare the name of each level with ours.
    #[test]
    fn every_effect_has_the_name_of_bn() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/json");
        let text = std::fs::read_to_string(root.join("effects.json")).unwrap();
        let rows: Vec<Value> = serde_json::from_str(&text).unwrap();
        let mut found = 0;
        for id in crt_core::Catalog::load(&root)
            .unwrap()
            .modifier_rules()
            .map(|(id, _)| id)
        {
            assert_ne!(name(Language::En, id, 1), id);
            assert_ne!(name(Language::Ko, id, 1), id);
            let Some(row) = rows.iter().find(|r| r["id"] == id) else {
                continue;
            };
            let names = row["name"].as_array().into_iter().flatten();
            for (level, bn) in (1..).zip(names) {
                let bn = bn.as_str().or_else(|| bn["str"].as_str()).unwrap();
                assert_eq!(name(Language::En, id, level), bn, "{id} {level}");
                found += 1;
            }
        }
        for &(id, _) in NAMES {
            let Some(row) = rows.iter().find(|r| r["id"] == id) else {
                continue;
            };
            let names = row["name"].as_array().into_iter().flatten();
            for (level, bn) in (1..).zip(names) {
                let bn = bn.as_str().or_else(|| bn["str"].as_str()).unwrap();
                assert_eq!(name(Language::En, id, level), bn, "{id} {level}");
            }
        }
        assert_eq!(name(Language::En, "mutating", 1), "Crawling skin");
        assert_eq!(name(Language::En, "mutating", 2), "Crawling flesh");
        assert_eq!(name(Language::En, "mutating", 3), "Twisting flesh");
        assert!(found > 60, "{found}");
        assert_eq!(name(Language::En, "drunk", 0), "Tipsy");
        assert_eq!(name(Language::En, "drunk", 90), "Dead Drunk");
        assert_eq!(name(Language::En, "from_a_mod", 1), "from_a_mod");
        assert_eq!(part(Language::Ko, "mouth"), "입");
    }
}
