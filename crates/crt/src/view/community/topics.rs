//! The list of a whole conversation: what the resident says and every reply,
//! with the chance of a trial, the reason of a lock and the warning of a
//! fight. The order of the replies is that of the engine.
use crt_core::{
    community::{NpcReport, Speech, TalkLock, TalkReply, TalkTrial, TalkView},
    World,
};

use crate::{
    controls::{
        community::{Aside, OKAY},
        panels::PanelMenu,
        CommunityMenu, Session,
    },
    messages::Message,
    translate::Tongue,
    view::{
        marks::Tone,
        names::resident_names,
        panels::{DialogueLine, ListPanel, PanelRow, Passage},
        Language,
    },
};

/// Stable ids of the replies of one visit of a topic. They do not depend on
/// the language or the screen. Each is above every resident id and exact in a
/// JSON client.
pub(crate) fn reply_ids(id: u32, view: &TalkView) -> Vec<u64> {
    let mut ids: Vec<u64> = Vec::new();
    for (i, reply) in view.replies.iter().enumerate() {
        let same = view.replies[..i].iter().filter(|r| r.text == reply.text);
        let parts = [
            &id.to_le_bytes()[..],
            &view.visit.to_le_bytes(),
            view.topic.as_bytes(),
            reply.text.as_bytes(),
            &(same.count() as u64).to_le_bytes(),
        ];
        // FNV-1a. The hasher of the standard library may change its result.
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for part in parts {
            for &byte in part.iter().chain(&[0xff]) {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        let mut row = (hash & ((1 << 52) - 1)) | (1 << 52);
        while ids.contains(&row) {
            row = (row + 1) | (1 << 52);
        }
        ids.push(row);
    }
    ids
}

pub(crate) fn trial_name(language: Language, trial: TalkTrial) -> &'static str {
    match trial {
        TalkTrial::Lie => language.text("거짓말", "LIE"),
        TalkTrial::Persuade => language.text("설득", "PERSUADE"),
        TalkTrial::Intimidate => language.text("위협", "INTIMIDATE"),
    }
}

/// The text of a reply as BN writes it, with the chance of its trial.
pub(crate) fn reply_text(world: &World, language: Language, reply: &TalkReply) -> String {
    let text = language.speech(world, &reply.speech);
    match reply.trial {
        Some((trial, chance)) => {
            let name = trial_name(language, trial);
            format!("[{name} {chance}%] {text}")
        }
        None => text,
    }
}

pub(crate) fn lock_reason(world: &World, language: Language, lock: &TalkLock) -> String {
    let tr = |ko: String, en: String| if language.korean() { ko } else { en };
    // Only items have a name for the player. The id of a variable, an effect
    // or a mission means nothing on the screen.
    let about = |ko: &str, en: &str, id: &str| {
        let data = world.map().catalog();
        let why = language.text(ko, en);
        match data.item_kind(id) {
            Some(_) => format!("{why}: {}", language.item_name_by_id(data, id)),
            None => format!("{why}."),
        }
    };
    match lock {
        TalkLock::OutOfReach => tr(
            "가까이 다가가야 합니다.".into(),
            "You need to move closer.".into(),
        ),
        TalkLock::Unsupported(name) if name == "leave the vehicle first" => tr(
            "먼저 차량에서 내려야 합니다.".into(),
            "They have to leave the vehicle first.".into(),
        ),
        TalkLock::Unsupported(name) => about("CRT에 아직 없는 기능", "Not in CRT yet", name),
        TalkLock::Mission(name) => about("의뢰로만 정해집니다", "Decided by a mission", name),
        TalkLock::Credit(cents) => {
            let sum = format!("${}.{:02}", cents / 100, cents % 100);
            tr(
                format!("거래 잔액이 {sum} 모자랍니다."),
                format!("You need {sum} more credit."),
            )
        }
        TalkLock::Items { item, count } => {
            let name = language.item_name_by_id(world.map().catalog(), item);
            tr(
                format!("필요한 물건: {name} ×{count}"),
                format!("Needs: {name} ×{count}"),
            )
        }
        TalkLock::Distrust => tr(
            "상대 세력이 당신을 믿지 않습니다.".into(),
            "Their faction distrusts you.".into(),
        ),
        TalkLock::NothingToGive => tr(
            "줄 물건이 없습니다.".into(),
            "They have nothing to give.".into(),
        ),
        TalkLock::MissionUnavailable => tr(
            "지금은 이 의뢰를 할 수 없습니다.".into(),
            "This mission is not available now.".into(),
        ),
        TalkLock::WorkUnavailable => tr(
            "지금은 그 작업을 할 수 없습니다.".into(),
            "They cannot do that work right now.".into(),
        ),
    }
}

/// The residents that the player can start to talk with.
pub(crate) fn partners<'a>(world: &'a World) -> impl Iterator<Item = &'a crt_core::community::Npc> {
    CommunityMenu::neighbors(world).filter(move |npc| world.npc_in_reach(npc))
}

/// The row of one reply: its text, and why it is locked or dangerous.
pub(crate) fn reply_row(world: &World, language: Language, reply: &TalkReply, id: u64) -> PanelRow {
    let tr = |ko, en| language.text(ko, en);
    let mut row = PanelRow::new(id, [reply_text(world, language, reply)]);
    row.enabled = reply.locked.is_none();
    row.danger = reply.hostile || reply.helpless;
    if let Some(lock) = &reply.locked {
        row.detail = lock_reason(world, language, lock);
    } else if reply.hostile {
        row.detail = tr(
            "공격받을 수 있습니다. 그래도 말하려면 Y.",
            "You may be attacked. Press Y to say it anyway.",
        )
        .into();
    } else if reply.helpless {
        row.detail = tr(
            "무방비가 됩니다. 그래도 말하려면 Y.",
            "You will be helpless. Press Y to say it anyway.",
        )
        .into();
    }
    row
}

pub(crate) fn content(game: &Session, menu: &PanelMenu, language: Language) -> ListPanel {
    let tr = |ko, en| language.text(ko, en);
    let world = &game.mission.world;
    let talk = world
        .talking_to()
        .and_then(|id| Some((id, world.conversation(id)?)));
    let Some((id, view)) = talk else {
        let title = tr("대화할 상대", "Talk to whom?");
        let mut list = ListPanel::new("talk", title);
        list.rows = partners(world)
            .map(|npc| PanelRow::new(npc.id.into(), [language.resident_name(world, &npc.name)]))
            .collect();
        list.action('.', tr("대화하기", "Start talking"));
        return list;
    };
    let name = world.npc(id).map_or("", |npc| &npc.name);
    let name = language.resident_name(world, name);
    let mut list = ListPanel::new("talk", name);
    // Both the terminal and the web client use this finished line. A deed
    // already names the speaker and narration has no speaker at all.
    let spoken = |speech: &Speech| {
        let text = language.speech(world, speech);
        if game.mission.scenario_world() && speech.leading_mark().is_none() && !text.is_empty() {
            format!("{name}: \"{text}\"")
        } else {
            text
        }
    };
    let line = match &menu.aside {
        Some(aside) => aside_text(world, language, aside.topic, id),
        None => spoken(&view.speech),
    };
    list.passage = Some(Passage {
        paragraphs: line
            .lines()
            .filter(|p| !p.trim().is_empty())
            .map(str::to_owned)
            .collect(),
        history: menu
            .exchanges
            .iter()
            .map(|turn| DialogueLine {
                speech: spoken(&turn.line),
                reply: reply_text(world, language, &turn.reply),
            })
            .collect(),
        read: menu.read,
        words: [tr("대사", "Line").into(), tr("쪽", "Page").into()],
        ..Passage::default()
    });
    if menu.aside.is_some() {
        let mut okay = PanelRow::new(OKAY, [tr("확인", "Okay")]);
        okay.shortcut = Some('a');
        list.rows.push(okay);
        list.action('.', tr("확인", "Okay"));
        list.whole_action('x', tr("돌아가기", "Back"));
    } else {
        list.action('.', tr("말하기", "Say it"));
        list.whole_action('x', tr("대화 끝내기", "End the talk"));
        let ids = reply_ids(id, &view);
        list.rows = view
            .replies
            .iter()
            .zip(ids)
            .map(|(reply, row_id)| reply_row(world, language, reply, row_id))
            .collect();
        if game.mission.scenario_world() {
            // Assign before filtering. A filtered response keeps its letter.
            for (row, key) in list.rows.iter_mut().zip('a'..='z') {
                row.shortcut = Some(key);
            }
        }
    }
    if game.mission.scenario_world() {
        // The grid of BN: two lines of two, read across.
        let keys = [
            ('L', tr("살펴보기", "Look at")),
            ('S', tr("능력치 가늠", "Size up stats")),
            ('Y', tr("외치기", "Yell")),
            ('O', tr("속마음 확인", "Check opinion")),
        ];
        for (key, label) in keys {
            if key != 'Y' || world.senses_enabled() {
                list.whole_action(key, label);
            }
        }
    }
    list
}

/// BN tells these as lines of its topics TALK_LOOK_AT, TALK_SIZE_UP,
/// TALK_OPINION and TALK_SHOUT, and then offers one reply: Okay.
fn aside_text(world: &World, language: Language, aside: Aside, id: u32) -> String {
    let tr = |ko, en| language.text(ko, en);
    let Some(npc) = world.npc(id) else {
        return String::new();
    };
    match aside {
        Aside::Look => {
            let name = language.resident_name(world, &npc.name);
            let gender = if world.resident_is_man(npc) {
                tr("남자", "Male")
            } else {
                tr("여자", "Female")
            };
            let mut parts = vec![format!("{name}, {gender}")];
            let (weapon, worn) = super::resident_outfit(world, npc, language);
            if let Some(weapon) = weapon {
                parts.push(format!("{} {weapon}", tr("들고 있는 것:", "Wielding:")));
            }
            if !worn.is_empty() {
                parts.push(format!("{} {worn}", tr("착용:", "Wearing:")));
            }
            let data = world.map().catalog();
            let traits = world
                .visible_resident_traits(id)
                .into_iter()
                .map(|id| language.mutation_name(data, id))
                .collect::<Vec<_>>();
            if !traits.is_empty() {
                parts.push(format!("{} {}", tr("특성:", "Traits:"), traits.join(", ")));
            }
            parts.join(";   ")
        }
        Aside::Size => size_up(world, language, id),
        Aside::Opinion => {
            opinion_text(language, world.resident_opinion(id).expect("known speaker"))
        }
        Aside::Yell if world.is_deaf() => tr(
            "당신은 외쳤지만 자신의 목소리가 들리지 않습니다.",
            "You yell, but can't hear yourself.",
        )
        .into(),
        Aside::Yell => tr("당신은 소리쳤습니다.", "You yell.").to_owned(),
    }
}

/// Localize only the ranges and needs the observer can discern.
fn size_up(world: &World, language: Language, id: u32) -> String {
    let tr = |ko, en| language.text(ko, en);
    let Some(estimate) = world.size_up_resident(id) else {
        return tr(
            "아무것도 알아볼 수 없습니다.",
            "You can't make anything out.",
        )
        .into();
    };
    let labels = [
        tr("힘", "Str"),
        tr("민첩", "Dex"),
        tr("지능", "Int"),
        tr("지각", "Per"),
    ];
    let stats = labels
        .into_iter()
        .zip(estimate.stats)
        .filter_map(|(name, range)| {
            let range = range?;
            Some(format!("{name} {} - {}", range.start, range.end))
        })
        .collect::<Vec<_>>();
    let mut lines = vec![stats.join("  ")];
    if let Some(fatigue) = estimate.fatigue {
        let state = match fatigue {
            576.. => tr("탈진함", "Exhausted"),
            384.. => tr("매우 피곤함", "Dead tired"),
            192.. => tr("피곤함", "Tired"),
            _ => tr("피곤하지 않음", "Not tired"),
        };
        lines.push(state.into());
    }
    if let Some(seconds) = estimate.sleep_in {
        let time = crate::view::look::approx(language, seconds);
        lines.push(if language.korean() {
            format!("{time} 후 잠을 자야 함")
        } else {
            format!("Will need sleep in {time}")
        });
    }
    if let Some(seconds) = estimate.water_in {
        let time = crate::view::look::approx(language, seconds);
        lines.push(if seconds == 0 {
            tr("목마름", "Thirsty").into()
        } else if language.korean() {
            format!("{time} 후 물을 마셔야 함")
        } else {
            format!("Will need water in {time}")
        });
    }
    if estimate.hungry {
        lines.push(tr("배고픔", "Hungry").into());
    }
    lines.join("\n")
}

/// The words of `npc::opinion_text` for trust, fear, value and anger.
fn opinion_text(language: Language, [trust, fear, value, anger]: [i64; 4]) -> String {
    let tr = |ko, en| language.text(ko, en);
    let trust_word = match trust {
        ..=-10 => tr("완전히 불신함", "Completely untrusting"),
        -9..=-6 => tr("크게 불신함", "Very untrusting"),
        -5..=-3 => tr("불신함", "Untrusting"),
        -2..=2 => tr("불안해함", "Uneasy"),
        3..=4 => tr("신뢰함", "Trusting"),
        5..=9 => tr("크게 신뢰함", "Very trusting"),
        _ => tr("완전히 신뢰함", "Completely trusting"),
    };
    let fear_word = match fear {
        ..=-10 => tr(
            "당신을 우스울 만큼 무해하게 봄",
            "Thinks you're laughably harmless",
        ),
        -9..=-6 => tr("당신을 무해하게 봄", "Thinks you're harmless"),
        -5..=-3 => tr("두려워하지 않음", "Unafraid"),
        -2..=2 => tr("경계함", "Wary"),
        3..=5 => tr("두려워함", "Afraid"),
        6..=9 => tr("매우 두려워함", "Very afraid"),
        _ => tr("공포에 질림", "Terrified"),
    };
    let value_word = match value {
        ..=-10 => tr("당신을 큰 짐으로 여김", "Considers you a major liability"),
        -9..=-6 => tr("당신을 짐으로 여김", "Considers you a burden"),
        -5..=-3 => tr("당신을 성가시게 여김", "Considers you an annoyance"),
        -2..=2 => tr("당신에게 관심 없음", "Doesn't care about you"),
        3..=5 => tr("당신의 존재를 소중히 여김", "Values your presence"),
        6..=9 => tr("당신을 아낌", "Treasures you"),
        _ => tr("영원한 단짝!", "Best Friends Forever!"),
    };
    let anger_word = match anger {
        ..=-10 => tr("당신은 잘못할 수가 없음!", "You can do no wrong!"),
        -9..=-6 => tr("당신은 좋은 사람임", "You're good people"),
        -5..=-3 => tr("당신을 좋게 생각함", "Thinks well of you"),
        -2..=2 => tr("애매함", "Ambivalent"),
        3..=5 => tr("화가 남", "Pissed off"),
        6..=9 => tr("분노함", "Angry"),
        _ => tr("당신을 죽이려 함", "About to kill you"),
    };
    let [t, f, v, a] = [
        tr("신뢰", "Trust"),
        tr("두려움", "Fear"),
        tr("평가", "Value"),
        tr("분노", "Anger"),
    ];
    format!(
        "{trust_word} ({t}: {trust}); {fear_word} ({f}: {fear}); {value_word} ({v}: {value}); {anger_word} ({a}: {anger})"
    )
}

/// What happened after a reply.
pub(crate) struct Outcome<'a> {
    pub name: &'a str,
    /// The trial and its chance before the reply.
    pub trial: Option<(TalkTrial, u8)>,
    pub hostile: bool,
    /// The turn of the reply itself ended the talk.
    pub interrupted: bool,
    pub nothing_to_learn: bool,
}

/// One message for everything a reply did. None if the screen says enough.
pub(crate) fn result(world: &World, outcome: &Outcome, report: &NpcReport) -> Option<Message> {
    let [name_ko, name] = resident_names(world, outcome.name);
    let step = report.talk.clone().unwrap_or_default();
    let mut parts: [Vec<String>; 2] = Default::default();
    let mut add = |ko: String, en: String| {
        parts[0].push(ko);
        parts[1].push(en);
    };
    if let (Some(success), Some((trial, chance))) = (step.success, outcome.trial) {
        let (ko, en) = match (trial, success) {
            (TalkTrial::Persuade, true) => (
                format!("설득 성공 ({chance}%)"),
                format!("Persuasion worked ({chance}%)"),
            ),
            (TalkTrial::Persuade, false) => (
                format!("설득 실패 ({chance}%)"),
                format!("Persuasion failed ({chance}%)"),
            ),
            (TalkTrial::Lie, true) => ("거짓말 성공".into(), "The lie worked".into()),
            (TalkTrial::Lie, false) => ("거짓말 실패".into(), "The lie failed".into()),
            (TalkTrial::Intimidate, true) => ("위협 성공".into(), "Intimidation worked".into()),
            (TalkTrial::Intimidate, false) => ("위협 실패".into(), "Intimidation failed".into()),
        };
        add(ko, en);
    }
    if !report.received.is_empty() {
        let n = report.received.len();
        add(format!("받은 물건 {n}개"), format!("Received {n}"));
    }
    if !report.learned.is_empty() {
        let learned = report.learned.join(", ");
        add(format!("배움: {learned}"), format!("Learned: {learned}"));
    }
    if let Some(line) = &step.parting {
        let ko = Tongue::bundled_korean().speech(world, &step.parting_speech);
        add(
            format!("{name_ko}: \"{ko}\""),
            format!("{name}: \"{line}\""),
        );
    }
    if step.chatted {
        add(
            format!("{name_ko}(와)과 즐거운 대화를 나눴습니다."),
            format!("That was a pleasant conversation with {name}."),
        );
    }
    if outcome.hostile {
        add(format!("적대: {name_ko}"), format!("{name} turns hostile"));
    }
    if outcome.interrupted {
        add(
            "대화가 끊겼습니다.".into(),
            "The talk was interrupted.".into(),
        );
    }
    if outcome.nothing_to_learn {
        add(
            "지금 배울 수 있는 것이 없습니다.".into(),
            "Nothing to learn now.".into(),
        );
    }
    let tone = if outcome.hostile {
        Tone::Danger
    } else {
        match step.success {
            Some(false) => Tone::Warn,
            Some(true) => Tone::Good,
            None if step.chatted => Tone::Good,
            None => Tone::Plain,
        }
    };
    let [ko, en] = parts.map(|parts| parts.join("   "));
    (!en.is_empty()).then(|| Message::new(tone, &ko, &en))
}
