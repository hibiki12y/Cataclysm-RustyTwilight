//! What the use menu says about bombs that a hand can arm, and what the log
//! says of their ticks and blasts.

use super::{marks::Tone, messages::both, Language, View};
use crate::{messages::Message, mission::Mission};
use crt_core::{
    look_bearing, AttackSource, BombSound, Combatant, DamageType, Direction, ItemUse, ThrownTool,
    UseRule, World,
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
    format!("이미 켜져 있습니다. {left}초 뒤 터지니 던지거나 멀리 피하세요.")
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
        BombSound::Blast(_) => text("크게 터지는 소리", "a loud pop!"),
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
            let korean = if english.starts_with("Tick") {
                "째깍 소리"
            } else {
                "치익 하는 소리"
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
                        format!("바로 곁에서 {sound}가 들립니다."),
                        format!("From your position you hear {sound}"),
                    ),
                    Some(way) if !cry.seen => {
                        let way = bearing(language, way);
                        (
                            format!("{way}에서 {sound}가 들립니다."),
                            format!("From the {way} you hear {sound}"),
                        )
                    }
                    Some(_) => (format!("{sound}가 들립니다."), format!("You hear {sound}")),
                };
                Some(language.text(&ko, &en).replace("음가 ", "음이 "))
            })
        })
        .collect()
}

/// The sounds of bombs, then whom a blast hit, as BN prints them.
pub(super) fn news(game: &Mission) -> Vec<Message> {
    let mut news = cries(game);
    let attacks = game.world.combat_report().into_iter();
    let blasts: Vec<_> = attacks
        .flat_map(|log| &log.attacks)
        .filter(|attack| attack.source == AttackSource::Blast)
        .collect();
    for attack in &blasts {
        let mine = attack.defender == Combatant::Player;
        // The parts of the survivor have a line each.
        if mine || attack.damage.is_empty() {
            continue;
        }
        // Only the pressure of a blast is a bash.
        let blasted = attack.damage.iter().any(|it| it.kind == DamageType::Bash);
        let shredded = attack.damage.iter().any(|it| it.kind != DamageType::Bash);
        let dealt: u32 = attack.damage.iter().map(|it| u32::from(it.dealt)).sum();
        news.extend(both(Tone::Plain, |view: &View| {
            let who = view.actor(game, &attack.defender);
            let (ko, en) = match (blasted, shredded) {
                (true, true) => ("폭발과 파편", "the explosion and shrapnel"),
                (true, false) => ("폭발", "the explosion"),
                _ => ("파편", "the shrapnel"),
            };
            let (hurt_ko, hurt_en) = if dealt > 0 {
                (format!("피해 {dealt}"), format!("taking {dealt} damage"))
            } else {
                ("피해 없음".to_owned(), "but takes no damage".to_owned())
            };
            let ko = format!("{who}: {ko}에 맞음, {hurt_ko}.");
            let en = format!("{who} is hit by {en}, {hurt_en}.");
            Some(view.language.text(&ko, &en).to_owned())
        }));
    }
    let caught = blasts.iter().any(|attack| {
        attack.defender == Combatant::Player
            && attack.damage.iter().any(|it| it.kind == DamageType::Bash)
    });
    if caught {
        news.push(Message::new(
            Tone::Danger,
            "폭발에 휘말렸습니다!",
            "You're caught in the explosion!",
        ));
    }
    news
}
