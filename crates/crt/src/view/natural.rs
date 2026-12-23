//! Names of the extra strikes of mutations. The data only has an English
//! sentence with a place for the target, and the client reads no PO files.

use crt_core::{AttackReport, World};

use super::Language;

/// `attack_text_u` of the shipped mutations with a short name in each
/// language. A noun phrase needs no Korean particle after a name.
const NAMES: [(&str, &str, &str); 36] = [
    ("You sink your fangs into %s", "송곳니 박기", "Fangs"),
    (
        "You bite into %s with your large incisors",
        "앞니로 물기",
        "Incisors",
    ),
    ("You slash %s with a talon", "발톱 베기", "Talon"),
    ("You kick %s with your hooves", "발굽 차기", "Hooves"),
    (
        "You tear into %s with your saber teeth",
        "검치로 찢기",
        "Saber teeth",
    ),
    ("You headbutt %s with your horns", "뿔 들이받기", "Horns"),
    (
        "You headbutt %s with your curled horns",
        "휜 뿔 들이받기",
        "Curled horns",
    ),
    (
        "You stab %s with your pointed horns",
        "뾰족한 뿔 찌르기",
        "Pointed horns",
    ),
    (
        "You butt %s with your antlers",
        "사슴뿔 들이받기",
        "Antlers",
    ),
    ("You whap %s with your tail", "꼬리 치기", "Tail slap"),
    ("You sting %s with your tail", "꼬리 찌르기", "Tail sting"),
    ("You club %s with your tail", "꼬리 곤봉", "Tail club"),
    ("You bite %s with your fangs", "엄니로 물기", "Fang bite"),
    ("You nip at %s", "살짝 물기", "Nip"),
    ("You bite %s", "물기", "Bite"),
    ("You bite a chunk out of %s", "물어뜯기", "Tearing bite"),
    ("You peck %s", "부리 쪼기", "Peck"),
    (
        "You jackhammer into %s with your beak",
        "부리 연속 쪼기",
        "Rapid peck",
    ),
    ("You lash %s with a vine", "덩굴 채찍", "Vine lash"),
    (
        "You slap %s with your tentacle",
        "촉수 치기",
        "Tentacle slap",
    ),
    (
        "You rake %s with your tentacle",
        "촉수 할퀴기",
        "Tentacle rake",
    ),
    (
        "You kick %s with your large feet",
        "큰 발 차기",
        "Large feet",
    ),
    ("You tear into %s with your teeth", "이빨로 찢기", "Teeth"),
    ("You buffet %s with your wings", "날개 치기", "Wing buffet"),
    (
        "You kick %s with your massive feet",
        "거대한 발 차기",
        "Massive feet",
    ),
    ("You gore %s with your tusks", "엄니 들이받기", "Tusks"),
    (
        "You stab %s with your pointed tusks",
        "뾰족한 엄니 찌르기",
        "Pointed tusks",
    ),
    ("You sink your teeth into %s", "이빨 박기", "Deep bite"),
    (
        "You savagely tear into %s with your jaws",
        "턱으로 찢기",
        "Jaws",
    ),
    (
        "You rake %s with your toe claws",
        "발톱 할퀴기",
        "Toe claws",
    ),
    ("You whip %s with your tail", "꼬리 휘두르기", "Tail whip"),
    ("You lash %s with your tail", "꼬리 후려치기", "Tail lash"),
    ("You headbutt %s", "머리 들이받기", "Headbutt"),
    ("You tear into %s with your blades", "칼날로 찢기", "Blades"),
    (
        "You tear into %s with your serrated teeth",
        "톱니 이빨로 찢기",
        "Serrated teeth",
    ),
    ("You smash %s with your tail", "꼬리 내려치기", "Tail smash"),
];

/// The name of one `attack_text_u`. A text of another mod stands for itself,
/// with the name of the target in its place.
pub(super) fn name(language: Language, text: &str, target: &str) -> String {
    NAMES
        .iter()
        .find(|(source, ..)| *source == text)
        .map_or_else(
            || text.replacen("%s", target, 1),
            |&(_, ko, en)| language.text(ko, en).to_owned(),
        )
}

/// The name of the natural attack of a logged blow, or `None` for any other.
pub(super) fn label(
    language: Language,
    world: &World<'_>,
    attack: &AttackReport,
    target: &str,
) -> Option<String> {
    let strike = attack.mutation.as_ref()?;
    let text = world
        .map()
        .catalog()
        .mutation(&strike.id)
        .and_then(|m| m.traits.attacks.get(usize::from(strike.attack)))
        .map_or(strike.id.as_str(), |a| &a.player_text);
    Some(name(language, text, target))
}
