//! The words for [`WorldNews`], in Korean and English.

use crt_core::{Catalog, HalluNews, WorldNews};

use super::marks::Tone;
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
            let name = &catalog.monster_definition(id)?.name;
            Message::new(
                Tone::Danger,
                &format!("{name}에게 맞았습니다!"),
                &format!("The {name} hits you!"),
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
    };
    Some(message)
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
    }
}
