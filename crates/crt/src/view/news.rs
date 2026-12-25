//! The words for [`WorldNews`], in Korean and English.

use crt_core::{Catalog, FieldLine, FieldNews, HalluNews, ShotEffect, WorldNews};

use super::{marks::Tone, Language};
use crate::messages::Message;

pub(crate) fn line(catalog: &Catalog, news: &WorldNews) -> Option<Message> {
    let message = match news {
        WorldNews::Achievement(id) => {
            let name = &catalog.achievements_catalog().ok()?.get(id)?.name;
            Message::new(
                Tone::Good,
                &format!("업적을 달성했습니다: \"{name}\""),
                &format!("You completed the achievement \"{name}\"."),
            )
        }
        WorldNews::Hallu(phase) => {
            let (tone, ko, en) = hallu(*phase);
            Message::new(tone, ko, en)
        }
        WorldNews::PhantomHit(id) => {
            let def = catalog.monster_definition(id)?;
            let ko_name = Language::Ko.monster_name(def);
            let en_name = Language::En.monster_name(def);
            Message::new(
                Tone::Danger,
                &format!("{ko_name}에게 맞았습니다!"),
                &format!("The {en_name} hits you!"),
            )
        }
        WorldNews::SlimeTorn => Message::new(
            Tone::Warn,
            "점액이 몸에서 뜯겨 나가 스스로 움직입니다!",
            "Slime is torn from you, and moves on its own!",
        ),
        WorldNews::SlimeBorn => Message::new(
            Tone::Good,
            "집중하자 기분 좋게 갈라지며 새 슬라임이 태어납니다!",
            "You focus, and with a pleasant splitting feeling, birth a new slimespring!",
        ),
        WorldNews::SlimeHemmed => Message::new(
            Tone::Warn,
            "집중했지만 주위가 막혀 새 슬라임을 낳지 못했습니다!",
            "You focus, but are too hemmed in to birth a new slimespring!",
        ),
        WorldNews::OpenGround(id) => Message::new(
            Tone::Warn,
            &format!("그릴 수 없는 지형 {id}: 트인 땅입니다."),
            &format!("Cannot draw {id}: open ground instead."),
        ),
        WorldNews::Barbs => Message::new(
            Tone::Plain,
            "가시를 쏘아 보냅니다.",
            "You fire off some of your quills.",
        ),
        WorldNews::Shot(effect) => {
            let (tone, ko, en) = shot(*effect);
            Message::new(tone, ko, en)
        }
        WorldNews::Field(news) => field(news),
        WorldNews::Wail => Message::new(Tone::Danger, "찢어지는 비명 소리!", "A piercing wail!"),
        WorldNews::ColdHarm { part, frostbite } => {
            let ko_part = Language::Ko.body_part(*part);
            let en_part = Language::En.body_part(*part);
            if *frostbite {
                Message::new(
                    Tone::Danger,
                    &format!("동상 경고! 추위로 {ko_part} 부위가 손상되고 있습니다!"),
                    &format!("Frostbite warning! Cold is damaging your {en_part}!"),
                )
            } else {
                Message::new(
                    Tone::Danger,
                    &format!("저체온증 경고! 추위로 {ko_part} 부위가 손상되고 있습니다!"),
                    &format!("Hypothermia warning! Cold is damaging your {en_part}!"),
                )
            }
        }
        WorldNews::FishingGrade(grade) => {
            let words = crt_core::fishing_grade_words(*grade);
            Message::new(Tone::Plain, &words.ko, &words.en)
        }
    };
    Some(message)
}

fn shot(effect: ShotEffect) -> (Tone, &'static str, &'static str) {
    match effect {
        ShotEffect::Tangled => (
            Tone::Danger,
            "다리가 얽혀 넘어집니다!",
            "You are tangled and fall down!",
        ),
        ShotEffect::Paralyzing => (
            Tone::Danger,
            "독이 몸에 퍼지는 것이 느껴집니다!",
            "You feel poison coursing through your body!",
        ),
        ShotEffect::Envenomed => (Tone::Danger, "중독되었습니다!", "You're envenomed!"),
        ShotEffect::Venom => (
            Tone::Danger,
            "맹독이 퍼지며 온몸이 아픕니다…",
            "You feel venom flood your body, wracking you with pain…",
        ),
        ShotEffect::Stunned => (Tone::Danger, "충격에 정신이 멍합니다.", "You are stunned."),
    }
}

/// BN's `message` of a field for the survivor and `message_npc` for a
/// resident.
fn field(news: &FieldNews) -> Message {
    use FieldLine::*;
    let substance = match news.line {
        Sap => Some(("수액", "sap")),
        Soda => Some(("탄산음료", "soda")),
        Syrup => Some(("시럽", "syrup")),
        Glue => Some(("접착제", "glue")),
        StickyFuel => Some(("끈적한 연료", "sticky fuel")),
        _ => None,
    };
    let spill = match news.line {
        Oil => Some(("기름", "oil")),
        CookingOil => Some(("식용유", "cooking oil")),
        Lubricant => Some(("공업용 윤활유", "industrial lubricant")),
        SoapyWater => Some(("비눗물", "soapy water")),
        _ => None,
    };
    let who = news.who.as_deref();
    let (ko, en) = if let Some((ko, en)) = substance {
        match who {
            None => (
                format!("{ko}: 몸에 달라붙습니다!"),
                format!("The {en} sticks to you!"),
            ),
            Some(n) => (
                format!("{ko}: {n}의 몸에 달라붙습니다!"),
                format!("The {en} sticks to {n}!"),
            ),
        }
    } else if let Some((ko, en)) = spill {
        match who {
            None => (
                format!("{ko}에 미끄러집니다!"),
                format!("You slip on the {en}!"),
            ),
            Some(n) => (
                format!("{n}: {ko}에 미끄러집니다!"),
                format!("{n} slips on the {en}!"),
            ),
        }
    } else {
        match (news.line, who) {
            (Torched, Some(n)) => (
                format!("{n}: 불길에 휩싸입니다!"),
                format!("{n} is torched by flames!"),
            ),
            (IncendiaryBurn, Some(n)) => (
                format!("{n}: 소이 물질에 화상을 입습니다!"),
                format!("The incendiary burns {n}!"),
            ),
            (IncendiaryMelt, Some(n)) => (
                format!("{n}: 소이 물질이 살에 녹아듭니다!"),
                format!("The incendiary melts into {n}'s skin!"),
            ),
            (line, _) => {
                let (ko, en) = field_of_survivor(line);
                (ko.to_string(), en.to_string())
            }
        }
    };
    let tone = match news.line {
        FlameProof => Tone::Plain,
        _ => Tone::Danger,
    };
    Message::new(tone, &ko, &en)
}

/// The lines that only the survivor gets.
fn field_of_survivor(line: FieldLine) -> (&'static str, &'static str) {
    use FieldLine::*;
    match line {
        Sludge => (
            "진창이 걸쭉해 빠져나오려 안간힘을 씁니다.",
            "The sludge is thick.  You struggle to pull free.",
        ),
        Static => (
            "전파 잡음이 모든 소리를 덮습니다!",
            "Signal interference drowns out all sound!",
        ),
        Pollen => (
            "트리피드 꽃가루를 마셔 속이 메스껍습니다.",
            "You feel sick from inhaling the triffid pollen.",
        ),
        Torched => ("불길에 휩싸입니다!", "You're torched by flames!"),
        FlameProof => (
            "이 불길은 당신을 태우지 못합니다.",
            "These flames do not burn you.",
        ),
        Teleported => ("거칠게 순간이동합니다!", "You're violently teleported!"),
        Stung => ("벌에 쏘입니다!", "The bees sting you!"),
        IncendiaryBurn => ("소이 물질에 화상을 입습니다!", "The incendiary burns you!"),
        IncendiaryMelt => (
            "소이 물질이 살에 녹아듭니다!",
            "The incendiary melts into your skin!",
        ),
        GasSick => (
            "가스를 마셔 속이 메스껍습니다.",
            "The gas makes you feel sick.",
        ),
        // Lines with a substance are worded before this.
        Sap | Soda | Syrup | Glue | StickyFuel | Oil | CookingOil | Lubricant | SoapyWater => {
            ("", "")
        }
    }
}

fn hallu(phase: HalluNews) -> (Tone, &'static str, &'static str) {
    match phase {
        HalluNews::Strange => (
            Tone::Warn,
            "기분이 조금 이상합니다.",
            "You feel a little strange.",
        ),
        HalluNews::Dreamlike => (
            Tone::Warn,
            "세상이 꿈처럼 느껴집니다.",
            "The world takes on a dreamlike quality.",
        ),
        HalluNews::Nostalgic => (
            Tone::Warn,
            "갑자기 그리운 느낌이 듭니다.",
            "You have a sudden nostalgic feeling.",
        ),
        HalluNews::Breathing => (
            Tone::Warn,
            "주위의 모든 것이 숨 쉬기 시작합니다.",
            "Everything around you is starting to breathe.",
        ),
        HalluNews::Wrong => (
            Tone::Warn,
            "무언가 아주 크게 잘못된 느낌입니다.",
            "Something feels very, very wrong.",
        ),
        HalluNews::Fractals => (
            Tone::Danger,
            "프랙털 무늬가 눈앞에서 춤춥니다.",
            "Fractal patterns dance across your vision.",
        ),
        HalluNews::Boring => (
            Tone::Plain,
            "이제 모든 것이 너무 지루해 보입니다.",
            "Everything looks SO boring now.",
        ),
        HalluNews::Normal => (
            Tone::Plain,
            "상태가 정상으로 돌아옵니다.",
            "Things are returning to normal.",
        ),
        HalluNews::Sick => (
            Tone::Danger,
            "속이 메스껍습니다.",
            "You feel sick to your stomach.",
        ),
        HalluNews::NpcSay(pick) => match pick % 4 {
            0 => (
                Tone::Warn,
                "\"이제 슬슬 올라오는 것 같은데.\"",
                "\"I think it's starting to kick in.\"",
            ),
            1 => (
                Tone::Warn,
                "\"맙소사, 대체 무슨 일이야?\"",
                "\"Oh God, what's happening?\"",
            ),
            2 => (
                Tone::Warn,
                "\"그렇지… 전부 프랙털이었어!\"",
                "\"Of course… it's all fractals!\"",
            ),
            _ => (
                Tone::Warn,
                "\"어? 방금 그거 뭐였어?\"",
                "\"Huh?  What was that?\"",
            ),
        },
    }
}
