//! What the survivor says about the food, drink or medicine just taken, with
//! the words of BN's `Character::eat`, `iuse.cpp` and `consume_drug`.
use super::Language;
use crt_core::{DoseNote, Item, UseRule, World};

/// Korean for the `activation_message` of BN's drugs. A build with a
/// translation catalog uses that one.
const MESSAGES: &[(&str, &str)] = &[
    ("You apply some DMSO.", "디메틸 설폭사이드를 발랐습니다."),
    (
        "Even a close smell of this alien flower feels deeply intoxicating.",
        "이 외계 꽃은 가까이서 맡기만 해도 깊이 취합니다.",
    ),
    (
        "You start scarfing down the candy.  They taste a little funny though…",
        "사탕을 허겁지겁 먹었습니다. 그런데 맛이 조금 이상합니다…",
    ),
    (
        "You start scarfing down the delicious cake.  It tastes a little funny though…",
        "맛있는 케이크를 허겁지겁 먹었습니다. 그런데 맛이 조금 이상합니다…",
    ),
    (
        "You start scarfing down the delicious brownie.  It tastes a little funny though…",
        "맛있는 브라우니를 허겁지겁 먹었습니다. 그런데 맛이 조금 이상합니다…",
    ),
    ("You pop a melatonin tablet.", "멜라토닌 알약을 삼켰습니다."),
    (
        "You pop a nerve dampening tablet.",
        "신경 둔화 알약을 삼켰습니다.",
    ),
    (
        "You chew your caffeinated chewing gum.",
        "카페인 껌을 씹었습니다.",
    ),
    ("You take a caffeine pill.", "카페인 알약을 먹었습니다."),
    ("You chew your chewing tobacco.", "씹는 담배를 씹었습니다."),
    ("You light up the cigarette.", "담배에 불을 붙였습니다."),
    (
        "You light up the hand-rolled cigarette.",
        "말아 만든 담배에 불을 붙였습니다.",
    ),
    ("You light up the cigar.", "시가에 불을 붙였습니다."),
    ("You light up the joint.", "대마초에 불을 붙였습니다."),
    ("You light up the blunt.", "블런트에 불을 붙였습니다."),
    ("You snort a bump of coke.", "코카인을 코로 들이마셨습니다."),
    (
        "You smoke your crack rocks.  Mother would be proud.",
        "크랙을 피웠습니다. 어머니가 자랑스러워하시겠군요.",
    ),
    ("You chew your chewing gum.", "껌을 씹었습니다."),
    ("You chew your nicotine gum.", "니코틴 껌을 씹었습니다."),
    ("You shoot up.", "약을 주사했습니다."),
    (
        "You measure out a dose of GHB with the syringe.",
        "주사기로 GHB 한 회분을 쟀습니다.",
    ),
    ("You eat the pink tablet.", "분홍색 알약을 먹었습니다."),
    ("You smoke some meth.", "메스암페타민을 피웠습니다."),
    ("You smoke some tobacco.", "담배를 피웠습니다."),
    (
        "You smoke some weed.  Good stuff, man!",
        "대마초를 피웠습니다. 끝내주는데요!",
    ),
    (
        "You take a sip of purple.",
        "보라색 음료를 한 모금 마셨습니다.",
    ),
    ("You inject some vitamin B.", "비타민 B를 주사했습니다."),
    ("You inject some iron.", "철분을 주사했습니다."),
    (
        "You take a dab. Wow that's got some killer terpenes!",
        "대마 농축액을 들이마셨습니다. 테르펜이 끝내주는데요!",
    ),
    (
        "You take a dab of some wax.  *cough cough* good stuff!",
        "대마 왁스를 들이마셨습니다. *콜록콜록* 좋은 물건이군요!",
    ),
    (
        "You smoke some bad dabs.  Not a good idea.",
        "질 나쁜 농축액을 피웠습니다. 좋은 생각이 아니었습니다.",
    ),
    (
        "You smoke some really bad dabs.  Not a good idea.",
        "아주 질 나쁜 농축액을 피웠습니다. 좋은 생각이 아니었습니다.",
    ),
    (
        "You take a dab of some distillate.  Sooooo smooth...",
        "대마 증류액을 들이마셨습니다. 정말 부드럽습니다…",
    ),
    (
        "You hit your dab pen.  Sooooo smooth...",
        "대마 전자담배를 빨았습니다. 정말 부드럽습니다…",
    ),
    ("You feel AMAZING!", "기분이 끝내줍니다!"),
    (
        "You feel warm inside after eating the royal jelly.",
        "로열젤리를 먹으니 속이 따뜻해집니다.",
    ),
];

/// The message of an action that BN has in `iuse.cpp`.
fn action_words(action: &str) -> Option<(&'static str, &'static str)> {
    Some(match action {
        "XANAX" | "FLUMED" | "FLUSLEEP" => ("%s을(를) 먹었습니다.", "You take some %s."),
        "ANTIBIOTIC" => ("항생제를 먹었습니다.", "You take some antibiotics."),
        "WEAK_ANTIBIOTIC" => (
            "약한 항생제를 먹었습니다.",
            "You take some weak antibiotics.",
        ),
        "STRONG_ANTIBIOTIC" => (
            "강한 항생제를 먹었습니다.",
            "You take some strong antibiotics.",
        ),
        "FUNGICIDE" => ("살진균제를 사용했습니다.", "You use your fungicide."),
        "ANTIFUNGAL" => (
            "항진균제를 먹었습니다.",
            "You take some antifungal medication.",
        ),
        "ANTIPARASITIC" => (
            "구충제를 먹었습니다.",
            "You take some antiparasitic medication.",
        ),
        "DATURA" => ("흰독말풀 씨앗을 먹었습니다.", "You eat the datura seed."),
        _ => return None,
    })
}

/// The line for a serving of `item` that was just taken. It is empty for
/// medicine that has said its own words, as in BN's `consume_med`.
pub(super) fn taken(language: Language, world: &World, item: Item) -> String {
    let name = language.item_name_of(world, item);
    let filled = |text: &str| crate::translate::format_printf(text, &[name]);
    let data = world.map().catalog();
    let uses = world.item_definition(item).map(|def| &def.uses);
    let mut actions = uses.into_iter().flat_map(|uses| uses.values());
    let message = actions.clone().find_map(|action| match &action.rule {
        UseRule::Drug(drug) => drug.message.as_deref(),
        _ => None,
    });
    if let Some(english) = message {
        let known = MESSAGES.iter().find(|(en, _)| *en == english);
        let korean = known.map_or("%s을(를) 먹었습니다.", |&(_, ko)| ko);
        let found = language.lookup_inline(english, None, None);
        return filled(found.unwrap_or_else(|| language.text(korean, english)));
    }
    if let Some((ko, en)) = actions.find_map(|a| action_words(&a.action)) {
        return filled(language.text(ko, en));
    }
    let spoke = |note: &DoseNote| matches!(note, DoseNote::Use(_));
    let spoke = world.dose_notes().iter().any(spoke);
    let details = data.food_details(item);
    let (ko, en) = match details.as_ref().map(|food| food.category.as_str()) {
        Some("DRINK") => ("%s을(를) 마셨습니다.", "You drink your %s."),
        Some("MED") if spoke => return String::new(),
        Some("MED") => ("%s을(를) 복용했습니다.", "You take some %s."),
        _ => ("%s을(를) 먹었습니다.", "You eat your %s."),
    };
    filled(language.text(ko, en))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What: food, drink and medicine each say what BN says. Why: every pill
    /// was news of the form "Ate  aspirin". How: ask for the line of one item
    /// of each sort in both languages, and make sure that each message of a
    /// drug in the game data has Korean here.
    #[test]
    fn a_dose_is_described_with_the_words_of_bn() {
        let (data, _) = crate::client::tests::checkout();
        let spec = serde_json::json!({"rows": ["..."], "fill_ter": "t_floor"});
        let spec: crt_core::MapSpec = serde_json::from_value(spec).unwrap();
        let world = World::new(spec.build(data).unwrap(), crt_core::Point { x: 0, y: 0 });
        let world = world.unwrap();
        let line = |language, id| taken(language, &world, data.item_kind(id).unwrap());
        for (id, en) in [
            ("aspirin", "You take some aspirin."),
            ("cig", "You light up the cigarette."),
            ("vitamins", "You take the multivitamin."),
            ("antibiotics", "You take some antibiotics."),
            ("water_clean", "You drink your clean water."),
            ("apple", "You eat your apple."),
        ] {
            assert_eq!(line(Language::En, id), en);
            assert!(!line(Language::Ko, id).is_ascii(), "{id}");
        }
        for def in data.item_definitions().filter(|d| d.kind == "COMESTIBLE") {
            let drugs = def.uses.values().filter_map(|action| match &action.rule {
                UseRule::Drug(drug) => drug.message.as_deref(),
                _ => None,
            });
            for message in drugs {
                let plain = message.starts_with("You take some") || message.contains("%s");
                let known = MESSAGES.iter().any(|(en, _)| *en == message);
                assert!(plain || known, "{}: {message}", def.id);
            }
        }
    }
}
