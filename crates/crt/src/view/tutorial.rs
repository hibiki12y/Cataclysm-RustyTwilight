//! The lessons of the tutorial: BN's `tutorial_messages` snippets with the
//! keys of this game. A `{name}` stands for a key that the session looks up
//! in its own key table when the lesson appears.
use std::collections::BTreeMap;

use super::{
    panels::wrap,
    screen::{Line, Row, Screen, Span},
    Language, View, AMBER, DIM, PALE, RUST,
};
use crate::controls::Session;

pub(crate) struct Lesson {
    /// The id of the snippet in BN. A save holds it.
    pub id: &'static str,
    pub ko: &'static str,
    pub en: &'static str,
}

/// The keys that a waiting lesson names.
pub(crate) type Keys = BTreeMap<&'static str, String>;

macro_rules! lessons {
    ($($name:ident: $ko:expr, $en:expr;)*) => {
        $(pub(crate) const $name: Lesson = Lesson { id: stringify!($name), ko: $ko, en: $en };)*
        pub(crate) const LESSONS: &[&Lesson] = &[$(&$name),*];
    };
}

lessons! {
    INTRO: "카타클리즘 튜토리얼에 오신 것을 환영합니다! 게임을 하는 동안 이런 안내가 나와 기본 조작을 알려 줍니다. {close_card} 키로 닫습니다.",
        "Welcome to the Cataclysm tutorial! As you play, notes like this one will guide you through the basic actions. Press {close_card} to close a note.";
    MOVE: "화면의 '@'가 당신입니다. 이동 키: {moves}. 화살표 키도 됩니다. 제자리에서 기다리려면 '{wait}' 키를 누르십시오.",
        "The '@' on the screen is you. Move with these keys: {moves}. The arrow keys work too. To wait in place, press '{wait}'.";
    LOOK: "주변의 기호가 무엇인지 보려면 '{look}' 키로 둘러보십시오. 지형, 괴물, 물건을 알려 줍니다. '{menu}' 키는 지금 할 수 있는 행동을 모두 보여 줍니다.",
        "To learn what the symbols mean, press '{look}' to look around: terrain, monsters and items. The '{menu}' key lists everything you can do now.";
    OPEN: "옆의 '+'는 닫힌 문입니다. 그쪽으로 걸어가거나, '{open}' 키와 이동 키를 차례로 누르면 열립니다.",
        "The '+' next to you is a closed door. Walk into it, or press '{open}' and then a movement key.";
    CLOSE: "열린 문은 '{shut}' 키와 이동 키로 닫습니다. 문을 닫아 두면 괴물 무리를 크게 늦출 수 있습니다.",
        "Close an open door with '{shut}' and then a movement key. A closed door slows a crowd of monsters down a lot.";
    SMASH: "괴물은 대부분 닫힌 문을 부숴야 지나옵니다. 잠기거나 끼인 문은 거점 화면 '{homestead}'에서 '{bash}' 키와 방향으로 부술 수 있습니다.",
        "Most monsters must smash through a closed door. You can smash a stuck one: open '{homestead}', then press '{bash}' and a direction.";
    PICKUP: "물건이 있는 칸에 섰습니다. 주우려면 주변 목록 '{nearby}'을 열고 '{pick}' 키를 누르십시오.",
        "You stepped on a square with items. To pick one up, open the nearby list with '{nearby}' and press '{pick}'.";
    EXAMINE: "옆의 진열대에 물건이 있습니다. 옆 칸에서도 주변 목록 '{nearby}'으로 주울 수 있습니다.",
        "The rack next to you holds items. You can pick them up from here through the nearby list, '{nearby}'.";
    INTERACT: "지형과 가구를 다루는 방법은 '{menu}' 행동 목록에 있습니다. 둘러보기 '{look}'로 무엇이 있는지 먼저 확인하십시오.",
        "Actions on terrain and furniture are in the '{menu}' list. Look around with '{look}' to see what is there.";
    HIT_MONSTER: "괴물을 때리면 잠깐 주춤하여, 달아나거나 한 번 더 칠 틈이 납니다. 명중에는 민첩과 근접 기술이, 피해에는 힘이 작용합니다.",
        "A hit stuns a monster briefly, so you can escape or strike again. Dexterity and melee skill decide hits; strength decides damage.";
    PAIN: "다치면 대개 아픕니다. 심해지면 능력치가 떨어지고 훨씬 느려집니다. 코데인 같은 진통제를 먹거나 가라앉기를 기다리십시오.",
        "Damage often causes pain. As it grows, your stats drop and you slow down. Take a painkiller such as codeine, or wait it out.";
    RECOIL: "총을 쏘면 반동이 남아 명중률이 크게 떨어집니다. '{wait}' 키로 한 턴 쉬거나 걸으면 줄어듭니다. 힘이 셀수록 반동이 작습니다.",
        "Firing leaves recoil, which lowers your chance to hit. Wait a turn with '{wait}' or walk to shed it. Strength lowers recoil.";
    BUTCHER: "죽인 괴물은 시체를 남기곤 합니다. 시체 위에서 전술 화면 '{tactics}'의 '{butcher}' 키로 도축합니다. 날붙이가 필요합니다. 좀비 고기는 대개 상해 있습니다.",
        "A kill often leaves a corpse. Stand on it, open '{tactics}' and press '{butcher}' to butcher it. You need a blade. Zombie meat is tainted.";
    STAIRS: "옆의 '>'는 내려가는 계단입니다. 계단에 올라서서 '{down}' 키를 누르면 내려갑니다. '<'는 올라가는 계단이며 '{up}' 키를 씁니다.",
        "The '>' next to you leads down. Stand on it and press '{down}'. A '<' leads up; use '{up}' there.";
    DARK_NO_FLASH: "이 아래는 캄캄합니다! 빛이 없으면 바로 옆 칸만 보입니다. '{up}' 키로 위로 올라가 손전등을 찾으십시오.",
        "It is dark down here! Without light you see one square around you. Press '{up}' to go back up and find a flashlight.";
    DARK: "이 아래는 캄캄합니다! 다행히 손전등이 있습니다. '{light}' 키로 켜십시오.",
        "It is dark down here! Luckily you have a flashlight. Press '{light}' to turn it on.";
    PICKUP_WATER: "'~'는 물입니다. 이런 곳에서 빈 용기를 채울 수 있습니다. 거점 화면 '{homestead}'에서 '{fill}' 키와 방향을 누르십시오.",
        "'~' is water. You can fill containers here: open '{homestead}', then press '{fill}' and a direction.";
    TOOK_PAINKILLER: "방금 먹은 것은 진통제입니다. 통증은 능력치를 깎고 느리게 만드니 늘 챙기십시오. 센 약은 어지럽게 하고, 중독되는 것도 있습니다.",
        "That was a painkiller. Keep some at hand, as pain lowers stats and slows you. Strong ones make you woozy, and some are addictive.";
    TOOK_CIG: "방금 먹은 것은 몸에 효과를 남깁니다. 효과는 캐릭터 화면 '{character}'에서 봅니다. 대부분 잠깐이지만 병처럼 오래가는 것도 있습니다.",
        "That drug placed an effect on you. See your effects on the character screen, '{character}'. Most are short; some last until cured.";
    DRANK_WATER: "물을 마셔 갈증이 줄었습니다. 빈 병은 버려도 되지만, 나중에 물을 다시 담을 수 있습니다.",
        "You drank water and your thirst went down. You can drop the empty bottle, or keep it to fill again later.";
    GOT_ARMOR: "옷을 얻었습니다! 장비 목록 '{gear}'에서 고르고 '{equip}' 키로 입거나 벗습니다. '{drop}' 키는 내려놓습니다.",
        "That is a piece of clothing! In the gear list '{gear}', '{equip}' puts it on or takes it off, and '{drop}' drops it.";
    GOT_WEAPON: "좋은 무기입니다! 장비 목록 '{gear}'에서 고르고 '{equip}' 키로 듭니다. 근처에 좀비가 나타났습니다. 그쪽으로 이동하면 공격합니다.",
        "A good weapon! Wield it in the gear list '{gear}' with '{equip}'. A zombie has appeared nearby. To attack it, move into it.";
    GOT_FOOD: "먹을 것을 얻었습니다! 음식, 음료, 약은 목록에서 '{eat}' 키로 먹습니다. 음식은 상하며, 약은 오래가는 부작용이 있을 수 있습니다.",
        "Something to consume! Food, drink and pills are used with '{eat}' in a list. Food spoils, and drugs can have lasting effects.";
    GOT_TOOL: "도구를 얻었습니다! 도구는 '{menu}' 목록의 '{use}' 항목에서 씁니다. 충전이 필요한 것, 한 번 쓰는 것, 계속 쓰는 것이 있습니다.",
        "That is a tool! Use tools through '{use}' in the '{menu}' list. Some need charges, some work once, some last.";
    GOT_GUN: "총을 얻었습니다! 총은 강하지만 탄약이 필요합니다. 탄약의 피해를 바꾸고, 산포가 명중률에 영향을 줍니다. 연발이 되는 총도 있습니다.",
        "A firearm! Guns are strong but need ammunition. They change its damage, and their dispersion affects hits. Some fire bursts.";
    GOT_AMMO: "탄약을 얻었습니다. 피해량은 보통 명중의 최대치이며 급소는 더 아픕니다. 방어구는 피해를 줄이고, 관통력이 높으면 덜 줄입니다. 사거리와 산포도 있습니다.",
        "Ammunition. Its damage is the most of a normal hit; critical hits do more. Armor lowers it, less so with high pierce. It has range and dispersion.";
    WORE_ARMOR: "몸을 지켜 주는 옷을 입었습니다. 옷이 막는 피해는 타격과 베기입니다. 괴물은 대부분 타격이지만 베기가 더 치명적이며, 총알도 베기로 칩니다.",
        "You put on protective clothing. It defends against bashing and cutting. Most monsters bash, but cutting is deadlier. Bullets count as cutting.";
    WORE_STORAGE: "수납 공간이 큰 옷을 입었습니다. 훨씬 많이 지닐 수 있지만 무게 한도는 힘에 달려 있습니다. 몸놀림은 조금 둔해집니다. 캐릭터 화면: '{character}'.",
        "You put on clothing with ample storage. You can carry much more, though strength limits the weight. It also encumbers you. See '{character}'.";
    WORE_MASK: "환경에서 몸을 지키는 장비를 착용했습니다. 방독면은 연기와 독소를 막지만 숨쉬기가 힘들어 느려집니다. 캐릭터 화면: '{character}'.",
        "This gear protects against the environment. Masks stop smoke and toxins, but make breathing harder and slow you. See '{character}'.";
    GUN_LOAD: "총을 들었습니다. '{aim}' 키로 조준 화면을 열고 '{reload}' 키로 장전합니다. 탄약이 있어야 합니다. 탄약을 빼려면 '{unload}' 키를 누르십시오.",
        "You wield a gun. Open aiming with '{aim}' and reload with '{reload}', if you have the ammunition. Press '{unload}' to unload it.";
    GUN_FIRE: "총이 장전되었습니다. 좀비가 나타났습니다! '{aim}' 키로 조준을 열고 '{fire}' 키로 쏩니다. '{prev}'와 '{next}'로 대상을 바꾸고, Esc로 취소합니다.",
        "The gun is loaded and zombies have appeared! Press '{aim}' to aim and '{fire}' to fire. '{prev}' and '{next}' change the target; Esc cancels.";
    ACT_GRENADE: "수류탄의 핀을 뽑았습니다! 어서 던지십시오. 장비 목록 '{gear}'에서 고르고 '{throw}' 키를 누릅니다. 거리는 힘과 물건의 무게, 크기에 달려 있습니다.",
        "You pulled the pin! Throw it now: select it in the gear list '{gear}' and press '{throw}'. Range depends on strength, weight and size.";
    ACT_BUBBLEWRAP: "함정을 설치했습니다. 함정은 걸릴 때까지 남으며, 위험한 곳에서 잘 때 좋은 방비가 됩니다. 밟아 보십시오. 해롭지 않은 뽁뽁이입니다.",
        "You placed a trap. Traps stay until set off and guard you well while you sleep. Step on it: it is harmless bubble wrap.";
}

/// A lesson that covers the game.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub(crate) struct Card {
    pub title: &'static str,
    pub text: String,
    pub hint: String,
}

impl Card {
    /// The text in lines of at most `width` columns.
    pub(crate) fn wrapped(&self, width: usize) -> Vec<String> {
        wrap(&self.text, width)
    }
}

pub(crate) fn fill(text: &str, keys: &Keys) -> String {
    keys.iter().fold(text.to_owned(), |text, (name, key)| {
        text.replace(&format!("{{{name}}}"), key)
    })
}

/// None while no lesson waits.
pub(crate) fn card(game: &Session, language: Language) -> Option<Card> {
    let (lesson, keys) = game.lessons.front()?;
    let mut keys = keys.clone();
    keys.insert("moves", crate::controls::tutorial::move_keys(language));
    let close = keys.get("close_card").map_or("", String::as_str);
    Some(Card {
        title: language.text("튜토리얼", "Tutorial"),
        text: fill(language.text(lesson.ko, lesson.en), &keys),
        hint: format!("{close}: {}", language.text("닫기", "Close")),
    })
}

impl View {
    /// The lesson as a text screen in place of the game.
    pub(super) fn lesson(&self, game: &Session, cols: u16, rows: u16) -> Option<Screen> {
        let card = card(game, self.language)?;
        let row = |text: String, fg| Row {
            line: Line::from([Span {
                text: format!("  {text}"),
                fg: Some(fg),
                bg: None,
            }]),
            selected: false,
            pick: None,
        };
        let width = usize::from(cols).saturating_sub(4).min(68);
        let mut body = vec![row(String::new(), PALE), row(card.title.into(), AMBER)];
        body.push(row(String::new(), PALE));
        body.extend(card.wrapped(width).into_iter().map(|l| row(l, PALE)));
        body.extend([row(String::new(), PALE), row(card.hint, DIM)]);
        let span = |text: &str, fg| Span {
            text: text.into(),
            fg: Some(fg),
            bg: None,
        };
        Some(Screen {
            cols,
            rows,
            title: vec![span(" CATACLYSM", PALE), span("  RUSTY TWILIGHT", RUST)],
            objective: None,
            notice: None,
            body,
        })
    }
}
