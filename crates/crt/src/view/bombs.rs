//! What the use menu says about bombs that a hand can arm, and what the log
//! says of their ticks and blasts.

use super::{marks::Tone, messages::both, Language, View};
use crate::{messages::Message, mission::Mission};
use crt_core::{
    look_bearing, AttackReport, AttackSource, BombSound, Combatant, DamageType, Direction, ItemUse,
    ThrownTool, UseRule, World,
};

/// The time of a bomb before it is armed.
pub(super) fn preview(language: Language, world: &World, it: &ItemUse) -> Option<String> {
    let UseRule::Transform(rule) = &it.action.rule else {
        return None;
    };
    if !world.use_arms(it.item, it.slot) {
        return None;
    }
    let turns = |n: i64| n.saturating_add(1);
    Some(if rule.set_timer {
        let text = language.text("시간을 정해 켭니다.", "Asks for the time, then arms it.");
        text.to_owned()
    } else if let (Some(low), Some(high)) = (
        rule.random_charges.iter().min(),
        rule.random_charges.iter().max(),
    ) {
        let (low, high) = (turns(i64::from(*low)), turns(i64::from(*high)));
        let (ko, en) = (
            format!("{low}~{high}초 뒤 터집니다"),
            format!("Goes off in {low} to {high}s"),
        );
        language.text(&ko, &en).to_owned()
    } else {
        let left = turns(i64::from(rule.target_charges.unwrap_or(0)));
        let (ko, en) = (
            format!("{left}초 뒤 터집니다"),
            format!("Goes off in {left}s"),
        );
        language.text(&ko, &en).to_owned()
    })
}

/// The answer of a lit bomb in Korean, with the time that is left.
pub(super) fn ticking(world: &World, it: &ItemUse) -> String {
    let left = world.charge_stats(it.item).map_or(0, |stats| stats.fuse);
    let item = super::names::said_name(Language::Ko, world, it.kind);
    format!("이미 {item}의 타이머가 작동되었습니다. {left}초 뒤 터지니 멀리 떨어지는 편이 좋을 것 같습니다.")
}

/// BN writes the direction of a sound that comes from out of sight.
fn bearing(language: Language, toward: Direction) -> &'static str {
    use Direction::*;
    let (ko, en) = match toward {
        North => ("북쪽", "north"),
        NorthEast => ("북동쪽", "northeast"),
        East => ("동쪽", "east"),
        SouthEast => ("남동쪽", "southeast"),
        South => ("남쪽", "south"),
        SouthWest => ("남서쪽", "southwest"),
        West => ("서쪽", "west"),
        NorthWest => ("북서쪽", "northwest"),
    };
    language.text(ko, en)
}

/// The words of a sound, without the end of the sentence in English.
fn words(language: Language, world: &World, sound: BombSound) -> String {
    let text = |ko: &str, en: &str| language.text(ko, en).to_owned();
    match sound {
        // `explosion_funcs::regular`.
        BombSound::Blast(180..) => text("거대한 폭발음", "a huge explosion!"),
        BombSound::Blast(120..) => text("폭발음", "an explosion!"),
        BombSound::Blast(_) => text("큰 폭음", "a loud pop!"),
        BombSound::Flash => text("거대한 펑 소리", "a huge boom!"),
        BombSound::Tick(kind) => {
            let data = world.map().catalog();
            let uses = data
                .item_definition(data.item_id(kind))
                .map(|def| def.uses.values());
            let own = uses.into_iter().flatten().find_map(|a| match &a.rule {
                UseRule::Bomb(actor) => Some(actor.sound.as_deref().unwrap_or("Tick.")),
                _ => None,
            });
            let hissing = matches!(
                data.thrown_tool(kind),
                Some(ThrownTool::Firecracker | ThrownTool::FirecrackerPack)
            );
            let english = own.unwrap_or(if hissing { "ssss…" } else { "Tick!" });
            let korean = match english {
                "Tick!" => "째깍",
                "Hiss." => "쉬익",
                it if it.starts_with("Tick") => "틱",
                _ => "치이익",
            };
            let mut line = text(korean, english);
            // BN `ensure_punctuation`.
            if !language.korean() && !line.ends_with(['.', '!', '?', '…']) {
                line.push('.');
            }
            line
        }
    }
}

/// What the survivor heard of bombs. BN does not describe a blast on the own
/// square, which speaks for itself.
fn cries(game: &Mission) -> Vec<Message> {
    let world = &game.world;
    let here = world.player();
    let cries = world.bomb_cries().iter();
    cries
        .filter(|cry| cry.at != here || matches!(cry.sound, BombSound::Tick(_)))
        .filter_map(|cry| {
            both(Tone::Warn, |view| {
                let language = view.language;
                let sound = words(language, world, cry.sound);
                let (ko, en) = match look_bearing(here, cry.at) {
                    None => (
                        format!("{sound}이 주변에서 들렸습니다."),
                        format!("From your position you hear {sound}"),
                    ),
                    Some(way) if !cry.seen => {
                        let way = bearing(language, way);
                        (
                            format!("{way}에서 {sound}이 들립니다."),
                            format!("From the {way} you hear {sound}"),
                        )
                    }
                    Some(_) => (
                        format!("{sound}을 들었습니다."),
                        format!("You hear {sound}"),
                    ),
                };
                Some(
                    language
                        .text(&ko, &en)
                        .replace("소리이 ", "소리가 ")
                        .replace("소리을 ", "소리를 "),
                )
            })
        })
        .collect()
}

/// One creature that a blast hit and what it lost, as in `print_damage`. The
/// pressure of a blast is its only bash.
fn hurt(game: &Mission, attacks: &[&AttackReport]) -> Option<Message> {
    let defender = &attacks.first()?.defender;
    let rows = || attacks.iter().flat_map(|attack| &attack.damage);
    let blasted = rows().any(|it| it.kind == DamageType::Bash);
    let shredded = rows().any(|it| it.kind != DamageType::Bash);
    if !blasted && !shredded {
        return None;
    }
    let dealt: u32 = rows().map(|it| u32::from(it.dealt)).sum();
    let mine = *defender == Combatant::Player;
    let tone = if mine && dealt > 0 {
        Tone::Danger
    } else {
        Tone::Plain
    };
    both(tone, |view: &View| {
        let (ko, en) = match (blasted, shredded) {
            (true, true) => ("폭발과 파편", "the explosion and shrapnel"),
            (true, false) => ("폭발", "the explosion"),
            _ => ("파편", "the shrapnel"),
        };
        let (hurt_ko, hurt_en) = match (dealt, mine) {
            (0, true) => ("피해를 받지 않습니다".into(), "but take no damage".into()),
            (0, false) => ("피해를 받지 않습니다".into(), "but takes no damage".into()),
            _ => (
                format!("{dealt} 피해를 받습니다"),
                format!("taking {dealt} damage"),
            ),
        };
        let (ko, en) = if mine {
            (
                format!("{ko}에 맞아, {hurt_ko}."),
                format!("You are hit by {en}, {hurt_en}."),
            )
        } else {
            let who = view.actor(game, defender);
            (
                format!("{who}이(가) {ko}에 맞아, {hurt_ko}."),
                format!("{who} is hit by {en}, {hurt_en}."),
            )
        };
        Some(view.language.text(&ko, &en).to_owned())
    })
}

/// The sounds of bombs, then whom a blast hit, as BN prints them.
pub(super) fn news(game: &Mission) -> Vec<Message> {
    let mut news = cries(game);
    let attacks = game.world.combat_report().into_iter();
    let blasts: Vec<_> = attacks
        .flat_map(|log| &log.attacks)
        .filter(|attack| attack.source == AttackSource::Blast)
        .collect();
    let pressed =
        |attack: &AttackReport| attack.damage.iter().any(|it| it.kind == DamageType::Bash);
    let (mine, others): (Vec<_>, Vec<_>) = blasts
        .into_iter()
        .partition(|attack| attack.defender == Combatant::Player);
    if mine.iter().any(|attack| pressed(attack)) {
        news.push(Message::new(
            Tone::Danger,
            "폭발에 휘말렸습니다!",
            "You're caught in the explosion!",
        ));
    }
    // `print_damage`: the monsters, the residents, the survivor.
    let resident = |attack: &&AttackReport| matches!(attack.defender, Combatant::Resident(_));
    let (people, monsters): (Vec<_>, Vec<_>) = others.into_iter().partition(resident);
    for attack in monsters.into_iter().chain(people) {
        news.extend(hurt(game, &[attack]));
    }
    // The blast strikes each part of the survivor. BN gives the sum.
    news.extend(hurt(game, &mine));
    if game.world.pulse_drained() {
        news.push(Message::new(
            Tone::Danger,
            "EMP 폭발 때문에 내장 전력을 상실했습니다.",
            "The EMP blast drains your power.",
        ));
    }
    news
}
