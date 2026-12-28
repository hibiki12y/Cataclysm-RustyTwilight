//! The topic order and case-sensitive keys of BN's NPC Ally Tutorial.
use super::{row, Language, ListPanel, PanelRow, BACK, TIP};
use crate::view::panels::Passage;

type Text = (&'static str, &'static str);

const TOPICS: &[(char, Text, Text)] = &[
    ('u', ("반란", "Mutiny"), ("동료를 공격하거나 물건을 빼앗으면 신뢰를 잃습니다. 동료가 적대적으로 돌아설 수 있습니다.", "Mistreating allies can turn them against you. Keep them safe and respect their belongings.")),
    ('i', ("지시 내리기", "Giving Instructions"), ("가까이 있는 동료와 대화해 따라오거나 자리를 지키도록 요청할 수 있습니다.", "Talk to a nearby ally to ask them to follow you or guard a position.")),
    ('r', ("무전 통신", "Radio Communication"), ("멀리 떨어진 동료와 무전으로 연락하려면 양쪽에 무전기가 있어야 합니다.", "Long-distance radio contact requires a two-way radio at each end.")),
    ('s', ("외쳐서 지시하기", "Shouted Commands"), ("급박한 상황에서는 동료가 들을 수 있는 거리에서 지시하세요. 소리를 지르면 주변의 적도 들을 수 있습니다.", "Stay within hearing range when giving urgent orders. Shouting can also alert nearby enemies.")),
    ('c', ("전투", "Combat"), ("동료의 교전 규칙과 총기 사용 지침을 확인하세요. 사선에 들어서지 않도록 주의하세요.", "Check an ally's engagement and firearm rules. Keep clear of their line of fire.")),
    ('t', ("훈련과 학습", "Training and Learning"), ("대화로 동료가 가르칠 수 있는 기술을 확인하세요. 수업은 시간이 걸리므로 먼저 안전한 장소를 찾으세요.", "Ask about an ally's skills in conversation. Lessons take time, so find a safe place before starting.")),
    ('n', ("소지품과 장비", "Inventory and Equipment"), ("동료도 물건의 무게와 부피에 제약을 받습니다. 필요한 도구와 자신에게 맞는 장비를 나눠 주세요.", "Allies have limited carrying capacity. Share useful tools and equipment that fits.")),
    ('m', ("응급 처치", "First Aid"), ("동료의 상처를 살피고 붕대나 소독약을 준비하세요. 응급 처치 기술이 높으면 부상을 더 정확하게 파악할 수 있습니다.", "Examine wounds and keep bandages or antiseptic handy. First aid skill improves your assessment.")),
    ('a', ("작업", "Work Activities"), ("구역 관리에서 작업 장소를 지정하고 필요한 도구를 가까이 두세요. 동료에게 물품 정리나 농사 같은 일을 맡길 수 있습니다.", "Designate work areas in the zone manager and leave tools nearby. Allies can sort loot or help with farming.")),
    ('v', ("이동과 여행", "Movement and Travel"), ("따라오는 동료가 문이나 장애물을 지날 수 있는지 확인하세요. 떨어진 동료의 위치는 세력 화면에서 확인할 수 있습니다.", "Leave a clear path through doors and obstacles. Check the factions screen for the location of separated followers.")),
    ('h', ("말 타기", "Riding Horses"), ("길들인 말과 안장이 필요합니다. 말에 탄 상태에서는 옆에 있는 사람을 조사할 수 없습니다.", "Riding requires a tame horse and a saddle. Dismount before examining another person.")),
    ('g', ("경계 근무", "Guard Duty"), ("동료에게 자리를 지키도록 지시하면 한곳에 남습니다. 함께 출발하려면 다시 따라오도록 요청하세요.", "A guard stays at a post. Ask them to follow again when you are ready to leave.")),
    ('b', ("생체공학 장치", "Bionics"), ("생체공학 장치를 사용하려면 전력이 필요할 수 있습니다. 동료에게 필요한 연료와 전력을 확인하세요.", "Bionics may require power. Check what fuel and power an ally needs.")),
    ('S', ("사회적 교류", "Social Interaction"), ("동료와 대화해 상태를 확인하고 도움이 필요한지 물어보세요.", "Talk with your allies to check their condition and find out what they need.")),
    ('M', ("기타 규칙", "Miscellaneous Rules"), ("동료의 행동 규칙은 문을 닫거나 물건을 줍는 방식에도 영향을 줍니다. 동료에게 지시하기 전에 규칙을 확인하세요.", "Follower rules affect behavior such as closing doors and picking up items. Check them before giving orders.")),
    ('f', ("다른 생존자와 세력", "Other Survivors and Factions"), ("세력 화면에서 동료와 알게 된 집단을 확인하세요. 한 사람에 대한 행동이 그 세력과의 관계에 영향을 줄 수 있습니다.", "The factions screen shows followers and groups you know. Your treatment of one person may affect relations with their faction.")),
];

pub(super) fn topics(list: &mut ListPanel, id: u32, lang: Language) {
    list.title = lang.text("동료 도움말", "NPC Ally Tutorial").into();
    for &(key, (ko, en), (body_ko, body_en)) in TOPICS {
        list.rows.push(PanelRow {
            shortcut: Some(key),
            detail: lang.text(body_ko, body_en).into(),
            ..PanelRow::new(row(id, TIP | u64::from(key)), [lang.text(ko, en)])
        });
    }
}

pub(super) fn read(list: &mut ListPanel, id: u32, selected: u64, lang: Language) {
    let Some(&(_, (ko, en), (body_ko, body_en))) = TOPICS
        .iter()
        .find(|(key, _, _)| selected == TIP | u64::from(*key))
    else {
        return;
    };
    list.title = lang.text(ko, en).into();
    list.passage = Some(Passage {
        paragraphs: vec![lang.text(body_ko, body_en).into()],
        words: [
            lang.text("줄", "line").into(),
            lang.text("쪽", "page").into(),
        ],
        ..Default::default()
    });
    list.rows.push(PanelRow::new(
        row(id, BACK),
        [lang.text("돌아가기", "Back")],
    ));
}
