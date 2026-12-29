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
    ("확실합니다.", "It is certain."),
    ("분명히 그렇습니다.", "It is decidedly so."),
    ("의심할 여지가 없습니다.", "Without a doubt."),
    ("네, 틀림없습니다.", "Yes - definitely."),
    ("믿어도 됩니다.", "You may rely on it."),
    ("제가 보기에는 그렇습니다.", "As I see it, yes."),
    ("아마 그럴 겁니다.", "Most likely."),
    ("전망이 좋습니다.", "Outlook good."),
    ("네.", "Yes."),
    ("징조가 그렇다고 합니다.", "Signs point to yes."),
    ("흐릿하니 다시 해 보세요.", "Reply hazy, try again."),
    ("나중에 다시 물어보세요.", "Ask again later."),
    (
        "지금은 말하지 않는 편이 낫겠습니다.",
        "Better not tell you now.",
    ),
    ("지금은 예측할 수 없습니다.", "Cannot predict now."),
    ("집중하고 다시 물어보세요.", "Concentrate and ask again."),
    ("기대하지 마세요.", "Don't count on it."),
    ("제 대답은 아니요입니다.", "My reply is no."),
    ("제 소식통은 아니라고 합니다.", "My sources say no."),
    ("전망이 그리 좋지 않습니다.", "Outlook not so good."),
    ("매우 의심스럽습니다.", "Very doubtful."),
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
            Self::Bell { cow: true } => ("딸랑! 딸랑!", "Clank!  Clank!"),
            Self::Bell { cow: false } => ("따르릉! 따르릉!", "Ring!  Ring!"),
            Self::ScentWashed => (
                "물에 냄새가 씻겨 나갔습니다.",
                "The water washes away the scent.",
            ),
            Self::OwnScent => (
                "다시 자신의 체취가 납니다.",
                "You smell like yourself again.",
            ),
            Self::ArrowLit => ("화살에 불을 붙입니다!", "You light the arrow!"),
            Self::SolarUnfolded => (
                "배낭에서 태양 전지판을 펼쳤습니다. 아직 케이블로 연결해야 합니다.",
                "You unfold solar array from the pack.  You still need to connect it with a cable.",
            ),
            Self::CableIsOff => (
                "쓰려면 케이블 충전 장치를 켜세요.",
                "Activate your cable charging system to take advantage of it.",
            ),
            Self::SolarFolded => (
                "휴대용 태양 전지판을 배낭에 접어 넣었습니다.",
                "You fold your portable solar array into the pack.",
            ),
            Self::SolarUnplugged => (
                "휴대용 태양 전지판을 뽑아 배낭에 접어 넣었습니다.",
                "You unplug and fold your portable solar array into the pack.",
            ),
            Self::EyesWashed => (
                "눈에 묻은 점액을 씻어 냈습니다.",
                "You wash the slime from your eyes.",
            ),
            Self::Anticonvulsant => (
                "항경련제를 복용했습니다.",
                "You take some anticonvulsant medication.",
            ),
            Self::Antibiotic(Medicine::WeakAntibiotic) => (
                "감염 부위의 욱신거림이 줄었습니다. 아주 조금요.",
                "The throbbing of the infection diminishes.  Slightly.",
            ),
            Self::Antibiotic(Medicine::StrongAntibiotic) => (
                "훨씬 나아졌습니다. 거의 다 나은 것 같습니다.",
                "You feel much better - almost entirely.",
            ),
            Self::Antibiotic(_) => (
                "위약 효과일지도 모르지만, 약 기운이 돌면서 조금 나아진 느낌입니다.",
                "Maybe just placebo effect, but you feel a little better as the dose settles in.",
            ),
            Self::Tapeworm { pain: true } => (
                "뱃속에서 무언가가 죽으면서 창자가 아프게 경련합니다.",
                "Your bowels spasm painfully as something inside them dies.",
            ),
            Self::Tapeworm { pain: false } => (
                "뱃속에서 무언가가 죽으면서 창자가 조여듭니다.",
                "Your bowels clench as something inside them dies.",
            ),
            Self::Bloodworms => (
                "잠시 피부가 따끔거리고 핏줄이 가렵습니다.",
                "Your skin prickles and your veins itch for a few moments.",
            ),
            Self::Brainworms { pain: true } => (
                "머릿속에서 무언가가 죽으면서 머리가 충치처럼 욱신거립니다.",
                "Your head pounds like a sore tooth as something inside of it dies.",
            ),
            Self::Brainworms { pain: false } => (
                "머릿속의 압박감이 벌써 나아졌습니다.",
                "The pressure inside your head feels better already.",
            ),
            Self::Paincysts { pain: true } => (
                "관절의 통증이 사라졌습니다.",
                "The pain in your joints goes away.",
            ),
            Self::Paincysts { pain: false } => (
                "관절의 뻣뻣함이 사라졌습니다.",
                "The stiffness in your joints goes away.",
            ),
            Self::FungusDies => (
                "피부 아래가 타는 듯하다가 금세 가라앉습니다.",
                "You feel a burning sensation under your skin that quickly fades away.",
            ),
            Self::SporesWarm => (
                "잠시 피부가 따뜻해집니다.",
                "Your skin grows warm for a moment.",
            ),
            Self::ShakesStopped => ("떨림이 멈췄습니다.", "You stop shaking."),
            Self::Vaccine => (
                "백신을 주사했습니다. 튼튼해진 느낌입니다.",
                "You inject the vaccine. You feel tough.",
            ),
            Self::AsthmaRelief => (
                "당분간은 천식 발작을 걱정하지 않아도 됩니다.",
                "You no longer need to worry about asthma attacks, at least for a while.",
            ),
            Self::Exhausted => ("완전히 지친 느낌입니다.", "You feel completely exhausted."),
            Self::Wobbly => ("조금 휘청거립니다.", "You feel a bit wobbly."),
            Self::Adrenaline => (
                "아드레날린을 주사했습니다.",
                "You inject yourself with adrenaline.",
            ),
            Self::HeartSpasm => ("심장이 경련합니다!", "Your heart spasms!"),
            Self::JetInjector => (
                "제트 주사기로 약물을 주사했습니다.",
                "You inject yourself with the jet injector.",
            ),
            Self::HeartRacing => (
                "심장이 위험할 만큼 빠르게 뜁니다!",
                "Your heart is beating alarmingly fast!",
            ),
            Self::AcidGross => ("웩, 맛이 역겹습니다!", "Blech, that tastes gross!"),
            Self::AcidBurns => ("웩, 목이 타는 듯합니다!", "Blech, that burns your throat!"),
        };
        (ko.to_owned(), en.to_owned())
    }
}
