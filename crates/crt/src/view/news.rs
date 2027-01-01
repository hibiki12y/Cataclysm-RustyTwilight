//! The words for [`WorldNews`], in Korean and English.

use crt_core::{
    Catalog, FieldLine, FieldNews, FriendMove, FriendNews, FurnitureMove, FurnitureNews, HalluNews,
    ShotEffect, WorldNews,
};

use super::{
    marks::Tone,
    names::{said_languages, Called},
    Language,
};
use crate::messages::Message;

/// `called` gives the Korean name of a resident.
pub(crate) fn line(catalog: &Catalog, news: &WorldNews, called: Called) -> Option<Message> {
    let message = match news {
        WorldNews::Achievement(id) => {
            let name = &catalog.achievements_catalog().ok()?.get(id)?.name;
            let [ko, en] = said_languages().map(|language| language.data_text("achievement", name));
            Message::new(
                Tone::Good,
                &format!("도전과제를 달성했습니다: \"{ko}\""),
                &format!("You completed the achievement \"{en}\"."),
            )
        }
        WorldNews::Mutation { id, previous } => mutation(catalog, id, previous.as_ref())?,
        WorldNews::Hallu(phase) => {
            let (tone, ko, en) = hallu(*phase);
            Message::new(tone, ko, en)
        }
        WorldNews::PhantomHit(id) => {
            let def = catalog.monster_definition(id)?;
            let [ko_name, en_name] = said_languages().map(|language| language.monster_name(def));
            Message::new(
                Tone::Danger,
                &format!("{ko_name}에게 맞았습니다!"),
                &format!("The {en_name} hits you!"),
            )
        }
        WorldNews::SlimeTorn => Message::new(
            Tone::Warn,
            "슬라임이 몸에서 떨어져 나와 스스로 움직입니다!",
            "Slime is torn from you, and moves on its own!",
        ),
        WorldNews::SlimeBorn => Message::new(
            Tone::Good,
            "집중해서, 쾌활한 퐁 소리와 함께 새 슬라임 새끼를 낳았다!",
            "You focus, and with a pleasant splitting feeling, birth a new slimespring!",
        ),
        WorldNews::SlimeHemmed => Message::new(
            Tone::Warn,
            "집중해 봤지만, 새로운 슬라임 자식을 만들기엔 너무 비좁습니다!",
            "You focus, but are too hemmed in to birth a new slimespring!",
        ),
        WorldNews::OpenGround(id) => Message::new(
            Tone::Warn,
            &format!("그릴 수 없는 지형 {id}: 트인 땅입니다."),
            &format!("Cannot draw {id}: open ground instead."),
        ),
        WorldNews::Overburdened => Message::new(
            Tone::Danger,
            "너무 많은 짐을 들었다!",
            "You're overburdened!",
        ),
        WorldNews::Tumbled => Message::new(
            Tone::Danger,
            "몇몇 물품이 바닥으로 굴러떨어졌습니다.",
            "Some items tumble to the floor.",
        ),
        WorldNews::Strained => Message::new(
            Tone::Danger,
            "몸이 짊어진 짐에 짓눌립니다!",
            "Your body strains under the weight!",
        ),
        WorldNews::Downed => Message::new(
            Tone::Danger,
            "바닥에 쓰러졌습니다!",
            "You're knocked to the floor!",
        ),
        WorldNews::LostBalance { who: None } => Message::new(
            Tone::Danger,
            "공격을 받다가 균형을 잃었습니다!",
            "You lose your balance while being hit!",
        ),
        WorldNews::LostBalance { who: Some(name) } => {
            let ko = called(name);
            Message::new(
                Tone::Warn,
                &format!("{ko}이(가) 공격을 받다가 균형을 잃었습니다!"),
                &format!("{name} loses their balance while being hit!"),
            )
        }
        WorldNews::Barbs => Message::new(
            Tone::Plain,
            "가시를 쏘아 보냅니다.",
            "You fire off some of your quills.",
        ),
        WorldNews::Shot(effect) => {
            let (tone, ko, en) = shot(*effect);
            Message::new(tone, ko, en)
        }
        WorldNews::Field(news) => field(news, called),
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
        WorldNews::Friend(news) => friend(catalog, news),
        WorldNews::Furniture(news) => return furniture(catalog, news),
        WorldNews::HandsOff => Message::new(
            Tone::Plain,
            "잡고 있던 물체를 놓습니다.",
            "You let go of the grabbed object.",
        ),
        WorldNews::HeldGone => Message::new(
            Tone::Warn,
            "잡은 물체를 찾을 수 없습니다.",
            "Can't find grabbed object.",
        ),
        WorldNews::PutAway { who, item } => {
            let def = catalog.definition_for_item(*item)?;
            let korean = called(who);
            let [ko, en] = said_languages().map(|language| {
                let item = language.item_name(def);
                let words =
                    language.text("%s(이)가 %s(을)를 다시 넣었습니다.", "%s puts away the %s.");
                let who = language.text(&korean, who);
                crate::translate::format_printf(words, &[who, item])
            });
            Message::new(Tone::Plain, &ko, &en)
        }
        WorldNews::Broke { item, burst } => {
            let def = catalog.definition_for_item(*item)?;
            let [ko, en] = said_languages().map(|language| {
                let words = if *burst {
                    language.text("%s(이)가 터졌습니다!", "The %s bursts!")
                } else {
                    language.text("%s(이)가 산산조각 났습니다!", "The %s shatters!")
                };
                crate::translate::format_printf(words, &[language.item_name(def)])
            });
            Message::new(Tone::Warn, &ko, &en)
        }
        WorldNews::FishingGrade(grade) => {
            let words = crt_core::fishing_grade_words(*grade);
            Message::new(Tone::Plain, &words.ko, &words.en)
        }
    };
    Some(message)
}

/// BN `monster::name` of a creature that somebody named.
pub(crate) fn called(species: &str, name: Option<&str>) -> String {
    name.map_or_else(|| species.to_owned(), |name| format!("{species}: {name}"))
}

pub(crate) fn immovable(ko: &str, en: &str) -> Message {
    Message::new(
        Tone::Warn,
        &format!("{ko}(을)를 밀어낼 수 없습니다."),
        &format!("You cannot move the {en} out of the way."),
    )
}

/// BN rates an upgrade relative to the previous trait, a new gain against zero.
fn mutation(catalog: &Catalog, id: &str, previous: Option<&(String, bool)>) -> Option<Message> {
    let new = catalog.mutation(id).filter(|m| m.player_display)?;
    let old = previous.and_then(|(id, _)| catalog.mutation(id));
    let tone = if new.mixed_effect || old.is_some_and(|m| m.mixed_effect) {
        Tone::Warn
    } else {
        match new.points.cmp(&old.map_or(0, |m| m.points)) {
            std::cmp::Ordering::Greater => Tone::Good,
            std::cmp::Ordering::Less => Tone::Danger,
            std::cmp::Ordering::Equal => Tone::Plain,
        }
    };
    if new.name.is_empty() || new.name == new.id {
        return Some(Message::new(tone, "변이가 일어났습니다!", "You mutate!"));
    }
    let [ko, en] = said_languages().map(|lang| lang.mutation_name(catalog, id));
    let Some((prior, innate)) = previous
        .filter(|_| old.is_some_and(|m| m.player_display && !m.name.is_empty() && m.name != m.id))
    else {
        return Some(Message::new(
            tone,
            &format!("‘{ko}’ 변이를 얻었습니다!"),
            &format!("You gain a mutation called {en}!"),
        ));
    };
    let [from_ko, from_en] = said_languages().map(|lang| lang.mutation_name(catalog, prior));
    Some(if *innate {
        Message::new(
            tone,
            &format!("타고난 ‘{from_ko}’ 특성이 ‘{ko}’ 변이로 바뀌었습니다!"),
            &format!("Your innate {from_en} trait turns into {en}!"),
        )
    } else {
        Message::new(
            tone,
            &format!("‘{from_ko}’ 변이가 ‘{ko}’ 변이로 바뀌었습니다!"),
            &format!("Your {from_en} mutation turns into {en}!"),
        )
    })
}

/// BN `game::place_player` about a friend on the square.
fn friend(catalog: &Catalog, news: &FriendNews) -> Message {
    let [ko, en] = said_languages().map(|language| {
        called(
            language.monster_name_by_id(catalog, &news.id),
            news.name.as_deref(),
        )
    });
    let (tone, ko, en) = match news.how {
        FriendMove::Displaced => (
            Tone::Plain,
            format!("{ko}와(과) 자리를 바꾸었습니다."),
            format!("You displace the {en}."),
        ),
        FriendMove::Stuck => return immovable(&ko, &en),
        FriendMove::Pushed => (
            Tone::Plain,
            format!("{ko}(을)를 바깥으로 밀어냈습니다."),
            format!("You push the {en} out of the way."),
        ),
        FriendMove::Hemmed => (
            Tone::Warn,
            format!("{ko}(을)를 밀어낼 공간이 없습니다."),
            format!("There is no room to push the {en} out of the way."),
        ),
    };
    Message::new(tone, &ko, &en)
}

/// The lines of BN `grab`, `game::grabbed_furn_move` and `map::move_furn`.
pub(crate) fn furniture(catalog: &Catalog, news: &FurnitureNews) -> Option<Message> {
    use FurnitureMove::*;
    let def = catalog.furniture(&news.furniture)?;
    let names = said_languages().map(|language| language.terrain_or_furniture_name(def));
    let (tone, ko, en) = match &news.how {
        Grabbed => (Tone::Good, "%s(을)를 붙잡습니다.", "You grab the %s."),
        GrabbedHeavy => (
            Tone::Warn,
            "%s(을)를 붙잡습니다. 이거 진짜 무겁네요...",
            "You grab the %s. It feels really heavy.",
        ),
        Released => (
            Tone::Good,
            "%s(을)를 손에서 놓습니다.",
            "You release the %s.",
        ),
        Shifted => (Tone::Plain, "%s(을)를 옮깁니다.", "You move the %s."),
        Collided => (
            Tone::Plain,
            "%s(이)가 무언가에 부딪힙니다.",
            "The %s collides with something.",
        ),
        Strained => (
            Tone::Danger,
            "%s(이)가 너무 무거워 움직이기 힘듭니다!",
            "You strain yourself trying to move the heavy %s!",
        ),
        StuffInTheWay => {
            return Some(Message::new(
                Tone::Plain,
                "그쪽에 무언가가 있습니다.",
                "There's stuff in the way.",
            ))
        }
        Heavy => (
            Tone::Danger,
            "%s(은)는 정말로 무겁습니다!",
            "The %s is really heavy!",
        ),
        Failed => (
            Tone::Danger,
            "%s(을)를 옮기는데 실패했습니다.",
            "You fail to move the %s.",
        ),
        TooHeavy => (
            Tone::Danger,
            "%s(은)는 움직이기에 너무 무겁습니다.",
            "The %s is too heavy for you to budge.",
        ),
        Slow => (
            Tone::Plain,
            "%s(이)가 무거워서 움직이는데 시간이 오래 걸립니다!",
            "Moving the heavy %s is taking a lot of time!",
        ),
        RatherSlow => (
            Tone::Plain,
            "%s(이)가 무거워 움직이는데 시간이 좀 걸립니다.",
            "It takes some time to move the heavy %s.",
        ),
        Spilled => (
            Tone::Plain,
            "%s에서 물건들이 굴러떨어집니다!",
            "Stuff spills from the %s!",
        ),
        LetGo => (Tone::Plain, "%s(을)를 놓습니다.", "You let go of the %s."),
        SlidPast(terrain) => {
            let past = catalog.terrain(terrain)?;
            let [ko, en] = said_languages().map(|l| l.terrain_or_furniture_name(past));
            return Some(Message::new(
                Tone::Plain,
                &format!(
                    "{ko}(을)를 지나 미끄러져 갈 때 {}(을)를 놓았습니다.",
                    names[0]
                ),
                &format!("You let go of the {} as it slides past {en}.", names[1]),
            ));
        }
        Destroyed => (
            Tone::Warn,
            "붙잡고 있던 %s(이)가 파괴되었습니다!",
            "The %s you were grabbing is destroyed!",
        ),
    };
    let [ko, en] = [ko.replace("%s", names[0]), en.replace("%s", names[1])];
    Some(Message::new(tone, &ko, &en))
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
            "온몸에 독이 퍼지는게 느껴집니다!",
            "You feel poison coursing through your body!",
        ),
        ShotEffect::Envenomed => (Tone::Danger, "중독되었다!", "You're envenomed!"),
        ShotEffect::Venom => (
            Tone::Danger,
            "당신의 몸에 독이 흐르는게 느껴집니다. 고통이 당신을 쪼개버리는듯합니다…",
            "You feel venom flood your body, wracking you with pain…",
        ),
        ShotEffect::Stunned => (Tone::Danger, "충격에 정신이 멍합니다.", "You are stunned."),
    }
}

/// BN's `message` of a field for the survivor and `message_npc` for a
/// resident.
fn field(news: &FieldNews, called: Called) -> Message {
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
        Lubricant => Some(("윤활유", "industrial lubricant")),
        SoapyWater => Some(("비눗물", "soapy water")),
        _ => None,
    };
    let korean = news.who.as_deref().map(called);
    let who = korean.as_deref().zip(news.who.as_deref());
    let (ko, en) = if let Some((ko, en)) = substance {
        match who {
            None => (
                format!("{ko}: 몸에 달라붙습니다!"),
                format!("The {en} sticks to you!"),
            ),
            Some((ko_name, n)) => (
                format!("{ko}: {ko_name}의 몸에 달라붙습니다!"),
                format!("The {en} sticks to {n}!"),
            ),
        }
    } else if let Some((ko, en)) = spill {
        match who {
            None => (
                format!("{ko}에 미끄러집니다!"),
                format!("You slip on the {en}!"),
            ),
            Some((ko_name, n)) => (
                format!("{ko_name}: {ko}에 미끄러집니다!"),
                format!("{n} slips on the {en}!"),
            ),
        }
    } else {
        match (news.line, who) {
            (Torched, Some((ko_name, n))) => (
                format!("{ko_name}: 불길에 닿았다!"),
                format!("{n} is torched by flames!"),
            ),
            (IncendiaryBurn, Some((ko_name, n))) => (
                format!("{ko_name}: 소이제가 불타오르며 몸을 불태운다!"),
                format!("The incendiary burns {n}!"),
            ),
            (IncendiaryMelt, Some((ko_name, n))) => (
                format!("{ko_name}: 소이제가 불타오르며 피부를 녹인다!"),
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
        Torched => ("불길에 닿았다!", "You're torched by flames!"),
        FlameProof => ("불길에 불타오르지 않는다.", "These flames do not burn you."),
        Teleported => (
            "급격하게 공간이동이 되었다!",
            "You're violently teleported!",
        ),
        Stung => ("벌에 쏘입니다!", "The bees sting you!"),
        IncendiaryBurn => (
            "소이제가 불타오르며 몸을 불태운다!",
            "The incendiary burns you!",
        ),
        IncendiaryMelt => (
            "소이제가 불타오르며 피부를 녹인다!",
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
            "조금 이상한 기분이 들었습니다.",
            "You feel a little strange.",
        ),
        HalluNews::Dreamlike => (
            Tone::Warn,
            "마치 꿈 속에 있는 것만 같습니다.",
            "The world takes on a dreamlike quality.",
        ),
        HalluNews::Nostalgic => (
            Tone::Warn,
            "갑자기 향수에 잠깁니다.",
            "You have a sudden nostalgic feeling.",
        ),
        HalluNews::Breathing => (
            Tone::Warn,
            "주위의 모든 것이 숨쉬기 시작합니다.",
            "Everything around you is starting to breathe.",
        ),
        HalluNews::Wrong => (
            Tone::Warn,
            "뭔가 매우, 정말로 잘못된 것 같습니다.",
            "Something feels very, very wrong.",
        ),
        HalluNews::Fractals => (
            Tone::Danger,
            "눈 앞에 프랙탈 형상이 춤을 춥니다.",
            "Fractal patterns dance across your vision.",
        ),
        HalluNews::Boring => (
            Tone::Plain,
            "모든 것이 아주 심심하고 뻔해보입니다.",
            "Everything looks SO boring now.",
        ),
        HalluNews::Normal => (
            Tone::Plain,
            "뭔가 정상으로 돌아가는 것 같습니다.",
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
                "\"약빨이 듣는 것 같은데.\"",
                "\"I think it's starting to kick in.\"",
            ),
            1 => (
                Tone::Warn,
                "\"오 맙소사, 대체 무슨 일이 벌어지고 있는 거야?\"",
                "\"Oh God, what's happening?\"",
            ),
            2 => (
                Tone::Warn,
                "\"당연하지... 전부 프랙탈이야!\"",
                "\"Of course… it's all fractals!\"",
            ),
            _ => (
                Tone::Warn,
                "\"흠? 방금 그게 뭐였지?\"",
                "\"Huh?  What was that?\"",
            ),
        },
    }
}
