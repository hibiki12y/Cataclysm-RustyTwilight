//! What the survivor is told after a use of BN's `iuse.cpp` that has no other
//! result to show: medicine, bad food and small things to play with.

use crate::{Item, Medicine};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UseNote {
    Eyedrops(Item),
    EyesWashed,
    Anticonvulsant,
    /// A dose against an infected wound, unless the last one still works.
    Antibiotic(Medicine),
    Tapeworm {
        pain: bool,
    },
    Bloodworms,
    Brainworms {
        pain: bool,
    },
    Paincysts {
        pain: bool,
    },
    FungusDies,
    SporesWarm,
    ShakesStopped,
    Vaccine,
    AsthmaRelief,
    Exhausted,
    Wobbly,
    Adrenaline,
    HeartSpasm,
    JetInjector,
    HeartRacing,
    AcidGross,
    AcidBurns,
    Unpacked(Item),
    Packed(Item),
    SolarUnfolded,
    CableIsOff,
    SolarFolded,
    SolarUnplugged,
    Coin {
        item: Item,
        heads: bool,
    },
    /// One of the twenty answers, from 0.
    Answer {
        item: Item,
        answer: u8,
    },
    Die {
        item: Item,
        sides: u8,
        roll: u8,
    },
    /// A line of the item's `speech` rows.
    Speech {
        item: Item,
        line: u16,
    },
    Bell {
        cow: bool,
    },
    MaskedScent(Item),
    ScentWashed,
    OwnScent,
    ArrowLit,
}

/// The answers of `iuse::magic_8_ball`: ten good, five open and five bad.
const ANSWERS: [(&str, &str); 20] = [
    ("확실해.", "It is certain."),
    ("명확해.", "It is decidedly so."),
    ("의심의 여지가 없어.", "Without a doubt."),
    ("맞아 - 아주 명확해.", "Yes - definitely."),
    ("믿어도 좋아.", "You may rely on it."),
    ("내가 보기엔 맞아.", "As I see it, yes."),
    ("아마 그럴걸.", "Most likely."),
    ("전망이 좋아.", "Outlook good."),
    ("네.", "Yes."),
    ("표지가 긍정을 가리켰어.", "Signs point to yes."),
    (
        "답이 애매합니다. 다시 시도해보자.",
        "Reply hazy, try again.",
    ),
    ("나중에 다시 물어봐.", "Ask again later."),
    ("나중에 말해주는 게 좋겠어.", "Better not tell you now."),
    ("지금은 알 수 없어.", "Cannot predict now."),
    ("집중해서 다시 물어보자.", "Concentrate and ask again."),
    ("너무 믿지는 마.", "Don't count on it."),
    ("내 대답은 '아니'야.", "My reply is no."),
    ("내가 보기엔 '아니'야.", "My sources say no."),
    ("전망이 좋지 않아.", "Outlook not so good."),
    ("매우 의심스러워.", "Very doubtful."),
];

impl UseNote {
    /// Whether it is bad news.
    pub fn bad(self) -> bool {
        matches!(
            self,
            Self::Exhausted
                | Self::Wobbly
                | Self::HeartSpasm
                | Self::HeartRacing
                | Self::AcidGross
                | Self::AcidBurns
                | Self::CableIsOff
                | Self::Answer { answer: 15.., .. }
        )
    }

    /// The item that the sentence names.
    pub fn item(self) -> Option<Item> {
        match self {
            Self::Eyedrops(item)
            | Self::Unpacked(item)
            | Self::Packed(item)
            | Self::Coin { item, .. }
            | Self::Answer { item, .. }
            | Self::Die { item, .. }
            | Self::MaskedScent(item) => Some(item),
            _ => None,
        }
    }

    /// Korean and English, with the name of [`Self::item`] in that language.
    pub fn words(self, ko: &str, en: &str) -> (String, String) {
        let (ko, en) = match self {
            Self::Eyedrops(_) => {
                return (
                    format!("{ko}: 사용했습니다."),
                    format!("You use your {en}."),
                )
            }
            Self::MaskedScent(_) => {
                return (
                    format!("{ko}(으)로 체취를 가렸습니다."),
                    format!("You use the {en} to mask your scent."),
                )
            }
            Self::Unpacked(_) => {
                return (
                    format!("{ko}: 쓸 수 있게 풀었습니다."),
                    format!("You unpack your {en} for use."),
                )
            }
            Self::Packed(_) => {
                return (
                    format!("{ko}: 보관하기 좋게 꾸렸습니다."),
                    format!("You pack your {en} for storage."),
                )
            }
            Self::Coin { heads, .. } => {
                let (side_ko, side) = if heads {
                    ("앞면!", "Heads!")
                } else {
                    ("뒷면!", "Tails!")
                };
                return (
                    format!("{ko}: 던졌습니다. {side_ko}"),
                    format!("You flip a {en}. {side}"),
                );
            }
            Self::Answer { answer, .. } => {
                let (said_ko, said) = ANSWERS[usize::from(answer) % ANSWERS.len()];
                return (
                    format!("{ko}에 질문하고 뒤집었습니다. 답: {said_ko}"),
                    format!("You ask the {en}, then flip it. The {en} says: {said}"),
                );
            }
            Self::Die { sides, roll, .. } => {
                let (best_ko, best) = if roll == sides {
                    (" 대성공!", " Critical!")
                } else {
                    ("", "")
                };
                return (
                    format!("{ko}({sides}면)를 굴려 {roll}이(가) 나왔습니다.{best_ko}"),
                    format!("You roll a {roll} on your {sides} sided {en}.{best}"),
                );
            }
            // `World::speech_line` has the text.
            Self::Speech { .. } => return (ko.to_owned(), en.to_owned()),
            Self::Bell { cow: true } => ("깡! 깡!", "Clank!  Clank!"),
            Self::Bell { cow: false } => ("윙! 윙!", "Ring!  Ring!"),
            Self::ScentWashed => (
                "물에 냄새가 씻겨 나갔습니다.",
                "The water washes away the scent.",
            ),
            Self::OwnScent => (
                "이제 좀 멀쩡해진 기분입니다.",
                "You smell like yourself again.",
            ),
            Self::ArrowLit => ("화살에 불을 붙입니다!", "You light the arrow!"),
            Self::SolarUnfolded => (
                "배낭의 태양 전지판을 펼칩니다. 이 자체로는 쓸모가 없고, 케이블로 연결해야 합니다.",
                "You unfold solar array from the pack.  You still need to connect it with a cable.",
            ),
            Self::CableIsOff => (
                "케이블 충전 시스템을 활성화하면 충전이 시작될 것입니다.",
                "Activate your cable charging system to take advantage of it.",
            ),
            Self::SolarFolded => (
                "휴대용 태양 전지판을 배낭 안에 접어넣습니다.",
                "You fold your portable solar array into the pack.",
            ),
            Self::SolarUnplugged => (
                "케이블을 뽑고, 휴대용 태양 전지판을 배낭 안에 집어넣습니다.",
                "You unplug and fold your portable solar array into the pack.",
            ),
            Self::EyesWashed => (
                "눈에서 점액을 씻어냅니다.",
                "You wash the slime from your eyes.",
            ),
            Self::Anticonvulsant => (
                "항경련제를 복용합니다.",
                "You take some anticonvulsant medication.",
            ),
            Self::Antibiotic(Medicine::WeakAntibiotic) => (
                "감염된 부위의 욱신거리는 통증이 잦아듭니다. 약간은요.",
                "The throbbing of the infection diminishes.  Slightly.",
            ),
            Self::Antibiotic(Medicine::StrongAntibiotic) => (
                "기분이 훨씬 나아집니다 - 거의 완벽합니다.",
                "You feel much better - almost entirely.",
            ),
            Self::Antibiotic(_) => (
                "플라시보 효과일지도 모르지만, 약을 들이키고 나니 기분이 좀 나아집니다.",
                "Maybe just placebo effect, but you feel a little better as the dose settles in.",
            ),
            Self::Tapeworm { pain: true } => (
                "뱃속의 뭔가가 죽으면서 창자가 고통스럽게 경련합니다.",
                "Your bowels spasm painfully as something inside them dies.",
            ),
            Self::Tapeworm { pain: false } => (
                "뱃속의 뭔가가 죽으면서 창자가 꽉 죄입니다.",
                "Your bowels clench as something inside them dies.",
            ),
            Self::Bloodworms => (
                "피부가 따끔거리고 정맥이 잠시 가려워집니다.",
                "Your skin prickles and your veins itch for a few moments.",
            ),
            Self::Brainworms { pain: true } => (
                "머릿속의 뭔가가 죽으면서 머리가 마치 시린 이처럼 후들거립니다.",
                "Your head pounds like a sore tooth as something inside of it dies.",
            ),
            Self::Brainworms { pain: false } => (
                "머릿속의 압박감이 꽤 나아졌습니다.",
                "The pressure inside your head feels better already.",
            ),
            Self::Paincysts { pain: true } => (
                "관절에서 느껴지던 고통이 사라집니다.",
                "The pain in your joints goes away.",
            ),
            Self::Paincysts { pain: false } => (
                "결리던 관절이 나아집니다.",
                "The stiffness in your joints goes away.",
            ),
            Self::FungusDies => (
                "피부 밑에서 불타는 듯한 감각이 느껴지다가 빠르게 잦아듭니다.",
                "You feel a burning sensation under your skin that quickly fades away.",
            ),
            Self::SporesWarm => (
                "피부가 잠시 뜨거워집니다.",
                "Your skin grows warm for a moment.",
            ),
            Self::ShakesStopped => ("몸의 떨림이 멈춥니다.", "You stop shaking."),
            Self::Vaccine => (
                "백신을 주사했습니다. 튼튼해진 느낌입니다.",
                "You inject the vaccine. You feel tough.",
            ),
            Self::AsthmaRelief => (
                "천식 발작을 걱정하지 않아도 될 것 같습니다. 적어도 당분간은요.",
                "You no longer need to worry about asthma attacks, at least for a while.",
            ),
            Self::Exhausted => ("완전히 지쳤습니다.", "You feel completely exhausted."),
            Self::Wobbly => ("조금 어지럽습니다.", "You feel a bit wobbly."),
            Self::Adrenaline => (
                "스스로에게 아드레날린을 주사합니다.",
                "You inject yourself with adrenaline.",
            ),
            Self::HeartSpasm => ("심장이 경련을 일으킵니다!", "Your heart spasms!"),
            Self::JetInjector => (
                "제트 주사기로 약물을 주사합니다.",
                "You inject yourself with the jet injector.",
            ),
            Self::HeartRacing => (
                "심장이 미친듯이 빠르게 뜁니다!",
                "Your heart is beating alarmingly fast!",
            ),
            Self::AcidGross => ("우웩, 맛이 끔찍합니다!", "Blech, that tastes gross!"),
            Self::AcidBurns => (
                "우웩, 목이 타는 것 같습니다!",
                "Blech, that burns your throat!",
            ),
        };
        (ko.to_owned(), en.to_owned())
    }
}
