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
            ("마이커스 휴식", "Mycus Respite"),
            ("마이커스 분노", "Mycus Wrath"),
        ],
    ),
    (
        "anemia",
        &[
            ("철분 결핍", "Iron deficiency"),
            ("가벼운 빈혈", "Early anemia"),
            ("빈혈", "Anemia"),
        ],
    ),
    ("antitoxin", &[("항독제", "Antitoxin")]),
    ("assisted", &[("수술 보조받음", "Assisted")]),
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
    ("attention", &[("시선을 느끼는 중", "Being Watched")]),
    ("badpoison", &[("심각한 중독", "Badly Poisoned")]),
    ("blind", &[("눈멂", "Blind")]),
    ("blisters", &[("물집", "Blisters")]),
    ("cig", &[("니코틴", "Nicotine")]),
    ("cocaine_high", &[("약기운", "High")]),
    ("command_buff", &[("강화됨", "Empowered")]),
    ("contacts", &[("콘택트 렌즈", "Contact Lenses")]),
    ("corroding", &[("부식", "Corroding")]),
    ("datura", &[("독말풀 즐김", "Experiencing Datura")]),
    ("dazed", &[("멍함", "Dazed")]),
    (
        "deaf",
        &[
            ("청각 손상됨", "Impaired hearing"),
            ("귀울림", "Ringing ears"),
            ("귀먹음", "Deaf"),
        ],
    ),
    ("downed", &[("쓰러짐", "Downed")]),
    (
        "drunk",
        &[
            ("취기", "Tipsy"),
            ("취함", "Drunk"),
            ("심하게 취함", "Trashed"),
            ("술독에 빠짐", "Wasted"),
            ("꽐라", "Dead Drunk"),
        ],
    ),
    ("emp", &[("방전", "Discharge")]),
    ("fearparalyze", &[("공포상태", "Feared")]),
    ("feral_killed_recently", &[("심신 통제", "Lucidity")]),
    (
        "fetid_goop",
        &[("악취나는 끈끈이로 뒤덮임", "Covered in fetid goop")],
    ),
    (
        "formication",
        &[
            ("가려움", "Itchy skin"),
            ("피부 뒤틀림", "Writhing skin"),
            ("피부 속 벌레", "Bugs in skin"),
        ],
    ),
    ("glare", &[("눈부심", "Glare")]),
    ("got_checked", &[("검진완료", "Got a check-up")]),
    ("grabbed", &[("붙잡힘", "Grabbed")]),
    ("hypervitaminosis", &[("비타민 과잉증", "Hypervitaminosis")]),
    (
        "hypocalcemia",
        &[
            ("칼슘부족", "Hypocalcemia"),
            ("약해진 뼈", "Weak bones"),
            ("심하게 약해진 뼈", "Brittle bones"),
        ],
    ),
    (
        "hypovitA",
        &[
            ("비타민A 결핍", "VitA deficiency"),
            ("시력나쁨", "Poor vision"),
            ("야맹증", "Night blindness"),
        ],
    ),
    (
        "hypovitB",
        &[
            ("비타민 B12 부족", "B12 deficiency"),
            ("혈액응고 지연", "Slow healing"),
            ("차도 없음", "No healing"),
        ],
    ),
    (
        "iodine",
        &[("요오드화 포타슘 복용", "Took potassium iodide")],
    ),
    (
        "jetinjector",
        &[
            ("RX12 회복 후유증", "RX12 Healing Comedown"),
            ("RX12 회복 효과", "RX12 Healing Rush"),
        ],
    ),
    ("lack_sleep", &[("수면 부족", "Lacking Sleep")]),
    ("lactaid", &[("락타아제 보충제", "Lactase Supplement")]),
    ("melatonin", &[("멜라토닌 보충제", "Melatonin Supplements")]),
    ("meth", &[("메탐페타민에 취함", "High on Meth")]),
    (
        "migo_atmosphere",
        &[
            ("악취나는 공기", "Stinking air"),
            ("어지러운 공기", "Disorienting air"),
            ("어지러운 공기", "Disorienting air"),
            ("숨막히는 공기", "Smothering air"),
        ],
    ),
    ("motor_seizure", &[("발작", "Seizure")]),
    (
        "mutating",
        &[
            ("스믈거리는 피부", "Crawling skin"),
            ("스믈거리는 살", "Crawling flesh"),
            ("뒤틀리는 살", "Twisting flesh"),
        ],
    ),
    ("nausea", &[("메스꺼움", "Nausea")]),
    ("onfire", &[("불이 붙음", "On Fire")]),
    ("panacea", &[("만병통치약", "Panacea")]),
    (
        "paralyzepoison",
        &[
            ("감속됨", "Slowed"),
            ("감속됨", "Slowed"),
            ("감속됨", "Slowed"),
            ("감속됨", "Slowed"),
            ("감속됨", "Slowed"),
            ("느려짐", "Sluggish"),
            ("느려짐", "Sluggish"),
            ("느려짐", "Sluggish"),
            ("느려짐", "Sluggish"),
            ("느려짐", "Sluggish"),
            ("약간 마비됨", "Partially Paralyzed"),
            ("약간 마비됨", "Partially Paralyzed"),
            ("약간 마비됨", "Partially Paralyzed"),
            ("약간 마비됨", "Partially Paralyzed"),
            ("약간 마비됨", "Partially Paralyzed"),
            ("완전히 마비됨", "Totally Paralyzed"),
        ],
    ),
    ("pblue", &[("프러시안 블루 복용", "Took Prussian blue")]),
    ("pkill", PAINKILLERS),
    ("pkill1", PAINKILLERS),
    ("pkill2", PAINKILLERS),
    ("pkill3", PAINKILLERS),
    ("pkill_l", PAINKILLERS),
    ("poison", &[("중독", "Poisoned")]),
    ("rat", &[("쥐로 변신중", "Ratting")]),
    ("relax_gas", &[("진정제 가스", "Relaxation gas")]),
    ("sap", &[("수액 뒤덮임", "Sap-coated")]),
    (
        "scurvy",
        &[
            ("가벼운 괴혈병", "Early scurvy"),
            ("괴혈병", "Scurvy"),
            ("심한 괴혈병", "Bad Scurvy"),
        ],
    ),
    ("shakes", &[("떨림", "Shakes")]),
    ("slimed", &[("끈적거림", "Slimed")]),
    ("smoke", &[("연기를 들이킴", "Smoke")]),
    ("snow_glare", &[("눈에 반사된 햇빛", "Snow glare")]),
    (
        "spores",
        &[
            ("포자 약간 퍼짐", "Spore dusted"),
            ("포자 퍼짐", "Spore covered"),
            ("포자 심하게 퍼짐", "Spore coated"),
        ],
    ),
    (
        "stimpack",
        &[
            ("RX11 각성제 후유증", "RX11 Stimulant Comedown"),
            ("RX11 각성제 효과", "RX11 Stimulant Rush"),
        ],
    ),
    ("stung", &[("쏘임", "Stung")]),
    ("supercharged", &[("과충전", "Supercharged")]),
    ("teargas", &[("최루 가스", "Tear gas")]),
    ("teleglow", &[("차원 스트레스", "Dimensional Stress")]),
    (
        "took_antiasthmatic",
        &[("항천식제 복용", "Took antiasthmatic drugs")],
    ),
    ("took_antinarcoleptic", &[("물뽕 복용", "Took GHB")]),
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
            ("이상한 기분", "Weird feeling"),
            ("비현실적인 기분", "Otherworldly feeling"),
            ("돌연변이 폭풍", "Mutagenic cascade"),
        ],
    ),
    ("tpollen", &[("꽃가루 흡입", "Pollen Inhalation")]),
    ("tummy_tablet", &[("진정된 위장", "Soothed stomach")]),
    ("took_thorazine", &[("토라진 섭취", "Took Thorazine")]),
    (
        "valium",
        &[("항경련제 약물 복용", "Took anticonvulsant drugs")],
    ),
    ("venom_dmg", &[("중독된 상처", "Poisoned Wound")]),
    ("venom_weaken", &[("약화독", "Weakening Poison")]),
    ("visuals", &[("환각", "Hallucinating")]),
    ("weed_high", &[("약기운", "High")]),
    ("zapped", &[("감전됨", "Zapped")]),
    ("dazed_emote", &[("멍해짐 (감정표현)", "Dazed (emote)")]),
    ("high_emote", &[("기분좋음 (감정표현)", "High (emote)")]),
    ("drunk_emote", &[("취함 (감정표현)", "Drunk (emote)")]),
    (
        "evil_emote",
        &[("사악한 기운 (감정표현)", "Evil Aura (emote)")],
    ),
    (
        "heart_emote",
        &[("사랑에 빠진 (감정표현)", "In Love (emote)")],
    ),
    ("nausea_emote", &[("구역질 (감정표현)", "Nausea (emote)")]),
    (
        "shrieking_emote",
        &[("비명 (감정표현)", "Shrieking (emote)")],
    ),
    ("winded_emote", &[("숨참 (감정표현)", "Winded (emote)")]),
    ("tired_emote", &[("지침 (감정표현)", "Tired (emote)")]),
    ("bleed_emote", &[("출혈 (감정표현)", "Bleeding (emote)")]),
    (
        "downed_emote",
        &[("눕기 (감정표현)", "Laying Down (emote)")],
    ),
    ("poison_emote", &[("중독 (감정표현)", "Poison (emote)")]),
    (
        "bouldering_emote",
        &[("암벽타기 (감정표현)", "Bouldering (emote)")],
    ),
    ("hot_emote", &[("뜨거움 (감정표현)", "Hot (emote)")]),
    ("cold_emote", &[("추움 (감정표현)", "Cold (emote)")]),
    (
        "glowing_emote",
        &[("빛나는 기운 (감정표현)", "Glowing Aura (emote)")],
    ),
    (
        "blue_aura_emote",
        &[("푸른 기운 (감정표현)", "Blue Aura (emote)")],
    ),
    ("glare_emote", &[("예쁜척 (감정표현)", "Beauty (emote)")]),
    (
        "teargas_emote",
        &[("최루 가스 (감정표현)", "Teargas (emote)")],
    ),
    (
        "playing_instrument_emote",
        &[("음악적 (감정표현)", "Musical (emote)")],
    ),
    (
        "visuals_emote",
        &[("안절부절못함 (감정 표현)", "Tweaking (emote)")],
    ),
];

/// The gettext context of the two effect names that have one.
pub(super) fn context(raw: &str) -> Option<&'static str> {
    match raw {
        "Smoke" => Some("inhaled"),
        "Disabled" => Some("physically"),
        _ => None,
    }
}

/// BN's English name of an effect in the words of the player.
pub(crate) fn data_name(language: Language, raw: &str) -> String {
    match context(raw).and_then(|context| language.lookup_inline(raw, Some(context), None)) {
        Some(found) => found.to_owned(),
        None => language.data_text("effect", raw),
    }
}

/// Internal timers without a player-facing name (e.g. `hallu`, #352).
pub(crate) fn is_hidden(id: &str) -> bool {
    id == "hallu"
}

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

/// Localized display name for a relic- or bionic-granted effect (#439).
pub(crate) fn relic_name(
    language: Language,
    data: &crt_core::Catalog,
    id: &str,
    intensity: i32,
) -> String {
    let clamped = intensity.clamp(1, i32::from(u16::MAX)) as u16;
    match name(language, id, clamped) {
        known if known != id => known.to_owned(),
        _ => data
            .effect_display_name(id, intensity)
            .map_or_else(|| id.to_owned(), |raw| data_name(language, raw)),
    }
}

/// True when an effect has a player-facing display name in `NAMES` or the
/// loaded catalog, filtering unnamed internal marker effects (#540).
fn has_display_name(data: &crt_core::Catalog, id: &str, intensity: i32) -> bool {
    let clamped = intensity.clamp(1, i32::from(u16::MAX)) as u16;
    name(Language::En, id, clamped) != id || data.effect_display_name(id, intensity).is_some()
}

/// Relic-granted status effects not already listed by `native_modifiers()` (#439).
pub(crate) fn extra_relic_effects(world: &crt_core::World) -> Vec<(String, i32)> {
    let data = world.map().catalog();
    world
        .relic_granted_effects()
        .into_iter()
        .filter(|(id, intensity)| {
            !is_hidden(id)
                && has_display_name(data, id, *intensity)
                && !world.relic_blocks_effect(id)
                && !world.native_modifiers().any(|m| m.id == id)
        })
        .collect()
}

/// Active timed spell effects not already listed by `native_modifiers()` or
/// `extra_relic_effects()` (#536).
pub(crate) fn extra_spell_effects<'a>(
    world: &'a crt_core::World<'_>,
    data: &'a crt_core::Catalog,
) -> Vec<(&'a str, i32, u32)> {
    let relic = extra_relic_effects(world);
    let mut out: Vec<(&'a str, i32, u32)> = Vec::new();
    for effect in world.spell_effects() {
        let Some(status) = data.spell_effect_status(&effect.spell) else {
            continue;
        };
        if effect.seconds == 0
            || is_hidden(status)
            || !has_display_name(data, status, i32::from(effect.intensity.max(1)))
            || world.native_modifiers().any(|m| m.id == status)
            || relic.iter().any(|(id, _)| id == status)
            || out.iter().any(|(id, _, _)| *id == status)
        {
            continue;
        }
        out.push((status, i32::from(effect.intensity.max(1)), effect.seconds));
    }
    out
}

/// The name of one of BN's body parts.
pub(super) fn part(language: Language, id: &str) -> &str {
    let (ko, en) = match id {
        "torso" => ("상체", "Torso"),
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

    /// What: `is_hidden` hides internal effect timers like `hallu` while
    /// leaving player-facing effects visible. Why: #352 exposed raw `hallu`
    /// in the Effects UI alongside `visuals`. How: check `is_hidden` directly.
    #[test]
    fn hallu_is_hidden_while_visible_effects_remain() {
        assert!(is_hidden("hallu"));
        assert!(!is_hidden("visuals"));
        assert!(!is_hidden("drunk"));
    }

    /// What: `extra_relic_effects` and `relic_name` expose wielded relic
    /// `ench_effects` (such as `cold_ward` -> `"Ward Against Cold"`) for the
    /// `@` Effects UI while hiding unnamed internal markers like
    /// `arcana_evil_mimic_active` (#439, #540).
    /// Why: #439 UI follow-up previously read only timed `native_modifiers()`,
    /// and #540 leaked raw lowercase marker IDs with no `name`.
    /// How: load a minimal catalog with `cold_ward`, unnamed `marker_only`,
    /// and `moonstone_fang_on`, wield it, and assert only `cold_ward` is shown.
    #[test]
    fn relic_granted_effect_is_exposed_with_display_name() {
        let data = crt_core::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","color":"white","move_cost":2},
                {"type":"effect_type","id":"cold_ward","name":["Ward Against Cold"],
                 "base_mods":{"temp_min":[1]}},
                {"type":"effect_type","id":"arcana_evil_mimic_active","max_duration":"4 s"},
                {"type":"TOOL","id":"moonstone_fang_on","name":"moonstone fang",
                 "symbol":"!","color":"cyan","weight":"100 g","volume":"100 ml",
                 "relic_data":{"passive_effects":[{"conditions":["WIELD"],"ench_effects":[
                     {"effect":"cold_ward","intensity":1},
                     {"effect":"arcana_evil_mimic_active","intensity":1}
                 ]}]}}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: crt_core::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let mut w =
            crt_core::World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 })
                .unwrap();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.set_survivor(crt_core::Survivor::new(&data)).unwrap();
        let item = data.item_kind("moonstone_fang_on").unwrap();
        let id = w.give_starting_item(item).unwrap();
        w.wield_starting_item(id).unwrap();
        let extra = extra_relic_effects(&w);
        assert_eq!(extra, vec![("cold_ward".to_owned(), 1)]);
        assert_eq!(
            relic_name(Language::En, &data, "cold_ward", 1),
            "Ward Against Cold"
        );
    }

    /// What: `extra_spell_effects` exposes active timed spell effects (like
    /// `invisibility`) with localized names and duration while filtering hidden
    /// timers and duplicates (#536).
    /// Why: `@` `EFFECTS` and TUI `@ -> E` previously omitted `spell_effects()`.
    /// How: load `data/json` with `MagicalNights` spell progression, learn
    /// `invisibility`, restore a timed effect into `magic.progression.effects`,
    /// and assert `extra_spell_effects` and `relic_name` return it.
    #[test]
    fn spell_effect_is_exposed_with_duration_and_display_name() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut data = crt_core::Catalog::load(&root.join("json")).unwrap();
        let pack = root.join("mods/MagicalNights");
        data.load_spells(&pack.join("Spells")).unwrap();
        data.enable_spell_progression(&pack).unwrap();
        let spec: crt_core::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let mut w =
            crt_core::World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 })
                .unwrap();
        w.enable_wave(crt_core::Wave::CURRENT).unwrap();
        w.set_survivor(crt_core::Survivor::new(&data)).unwrap();
        w.enable_injuries().unwrap();
        w.enable_combat().unwrap();
        w.enable_magic(8, &[("invisibility", 0)]).unwrap();
        let mut snap = serde_json::to_value(w.snapshot().unwrap()).unwrap();
        snap["magic"]["progression"]["effects"] = serde_json::json!([
            {"spell":"invisibility","level":0,"seconds":10,"intensity":1}
        ]);
        let snap = serde_json::from_value(snap).unwrap();
        w.restore_snapshot(&snap, |_| unreachable!()).unwrap();
        let extra = extra_spell_effects(&w, &data);
        assert_eq!(extra, vec![("invisibility", 1, 10)]);
        assert_eq!(
            relic_name(Language::En, &data, "invisibility", 1),
            "Invisible"
        );
        assert_eq!(relic_name(Language::En, &data, "zapped", 1), "Zapped");
        assert_eq!(relic_name(Language::Ko, &data, "zapped", 1), "감전됨");
    }

    /// What: `extra_relic_effects` hides relic-granted effects blocked by
    /// `immune_effects` (e.g. `architect_cube` declaring both `blind` and
    /// `immune_effects: ["blind"]`) in `RELIC_IMMUNE_EFFECTS`, while leaving
    /// unblocked grants (`debug_clairvoyance`) visible and pre-gate `0.268.0`
    /// unchanged.
    /// Why: resolves the `#1031` display contradiction observed in `case106h`.
    /// How: hold a minimal `architect_cube` item in `Wave::of_release("0.268.0")`
    /// vs `Wave::CURRENT` and inspect `extra_relic_effects`.
    #[test]
    fn self_immune_relic_effect_is_hidden_in_current_wave() {
        let data = crt_core::Catalog::from_json(
            &serde_json::json!([
                {"type":"terrain","id":"t_floor","name":"floor","symbol":".","move_cost":2,"flags":["TRANSPARENT"]},
                {"type":"effect_type","id":"blind","name":["Blind"],"rating":"bad","max_duration":"1 h"},
                {"type":"effect_type","id":"debug_clairvoyance","name":["Debug Clairvoyance"],"max_duration":"1 h"},
                {"type":"TOOL","id":"cube","name":"cube","symbol":"]","weight":"100 g","volume":"100 ml",
                 "relic_data":{"passive_effects":[
                    {"conditions":["HELD"],"ench_effects":[{"effect":"debug_clairvoyance","intensity":1}]},
                    {"ench_effects":[{"effect":"blind","intensity":1}],"immune_effects":["blind"]}
                 ]}}
            ])
            .to_string(),
        )
        .unwrap();
        let spec: crt_core::MapSpec =
            serde_json::from_value(serde_json::json!({"rows":["."],"fill_ter":"t_floor"})).unwrap();
        let make = |wave: crt_core::Wave| {
            let mut w =
                crt_core::World::new(spec.build(&data).unwrap(), crt_core::Point { x: 0, y: 0 })
                    .unwrap();
            w.enable_wave(wave).unwrap();
            w.set_survivor(crt_core::Survivor::new(&data)).unwrap();
            w.give_starting_item(data.item_kind("cube").unwrap())
                .unwrap();
            w
        };

        let old = make(crt_core::Wave::of_release("0.268.0").unwrap());
        assert_eq!(
            extra_relic_effects(&old),
            vec![
                ("blind".to_owned(), 1),
                ("debug_clairvoyance".to_owned(), 1),
            ]
        );

        let cur = make(crt_core::Wave::CURRENT);
        assert_eq!(
            extra_relic_effects(&cur),
            vec![("debug_clairvoyance".to_owned(), 1)]
        );
    }
}
